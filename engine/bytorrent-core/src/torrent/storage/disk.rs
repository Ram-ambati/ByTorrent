// Portable random-access multi-file disk storage for BitTorrent v1 (Android, Windows, Linux).
//
// Key design details:
//   - Maps ANY `(torrent_offset, len)` range seamlessly across multiple files
//     (e.g., when a single 256 KiB piece spans `subtitle.srt`, `video.mp4`, and `poster.jpg`).
//   - Defense-in-depth path confinement: re-validates every path component AND verifies
//     that every opened file resolves strictly inside the canonicalized `base_dir`.
//   - Also provides `read_file_range(...)` so Step 5's loopback HTTP Range streaming server
//     can serve arbitrary byte ranges straight from disk.
//   - Uses standard `Seek + Read/Write` (no OS-specific `pread`/`pwrite` sprawl). Call from
//     Tokio using `tokio::task::spawn_blocking` so disk I/O never stalls async sockets.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::torrent::metadata::metainfo::TorrentMetadata;

/// One contiguous slice of a torrent byte range inside a single physical file.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct FileSpan {
    pub file_index: usize,
    pub file_offset: u64,
    pub length: u64,
}

#[derive(Debug)]
struct OpenFile {
    path: PathBuf,
    torrent_offset: u64,
    length: u64,
    handle: File,
}

/// Manages random-access reads and writes for one torrent under `base_dir`.
pub struct DiskStorage {
    files: Vec<OpenFile>,
    piece_length: u64,
    total_length: u64,
    piece_count: usize,
}

impl DiskStorage {
    /// Opens (creating folders/files as needed) storage for `meta` inside `base_dir`.
    pub fn open(base_dir: &Path, meta: &TorrentMetadata) -> io::Result<Self> {
        fs::create_dir_all(base_dir)?;
        let root = fs::canonicalize(base_dir)?;

        // Single-file torrents live at `<base_dir>/<name>`.
        // Multi-file torrents live under `<base_dir>/<name>/<file.path...>`.
        validate_safe_component(&meta.name)?;
        let is_single_file = meta.files.len() == 1
            && meta.files[0].path.len() == 1
            && meta.files[0].path[0] == meta.name;

        let mut opened = Vec::with_capacity(meta.files.len());
        for tf in &meta.files {
            let mut full_path = root.clone();
            if !is_single_file {
                full_path.push(&meta.name);
            }
            for part in &tf.path {
                validate_safe_component(part)?;
                full_path.push(part);
            }

            let parent = full_path
                .parent()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid file parent"))?;
            fs::create_dir_all(parent)?;

            // Verify parent resolves strictly INSIDE `root` (blocks symlink escapes).
            let canon_parent = fs::canonicalize(parent)?;
            if !canon_parent.starts_with(&root) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("path escapes download root: {}", full_path.display()),
                ));
            }

            let file_name = full_path
                .file_name()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
            let safe_target = canon_parent.join(file_name);
            if !safe_target.starts_with(&root) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "resolved file path escapes download root",
                ));
            }

            let handle = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false) // NEVER truncate — preserves downloaded data on resume!
                .open(&safe_target)?;

            // Pre-size only if shorter than expected (sparse-friendly & fast).
            let current_len = handle.metadata()?.len();
            if current_len < tf.length {
                handle.set_len(tf.length)?;
            }

            opened.push(OpenFile {
                path: safe_target,
                torrent_offset: tf.offset,
                length: tf.length,
                handle,
            });
        }

        Ok(Self {
            files: opened,
            piece_length: meta.piece_length,
            total_length: meta.total_length,
            piece_count: meta.piece_count(),
        })
    }

    /// Writes a complete verified (or assembled) piece across its matching file(s).
    pub fn write_piece(&mut self, piece_index: usize, data: &[u8]) -> io::Result<()> {
        let expected = self.expected_piece_size(piece_index)?;
        if data.len() as u64 != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "piece {piece_index} write size mismatch: got {}, expected {expected}",
                    data.len()
                ),
            ));
        }

        let start = (piece_index as u64) * self.piece_length;
        let spans = self.map_range(start, expected)?;
        let mut cursor = 0usize;

        for span in spans {
            let chunk_len = span.length as usize;
            let file = &mut self.files[span.file_index].handle;
            file.seek(SeekFrom::Start(span.file_offset))?;
            file.write_all(&data[cursor..cursor + chunk_len])?;
            cursor += chunk_len;
        }
        Ok(())
    }

    /// Reads an entire piece back from disk (for SHA-1 re-verification or uploading).
    pub fn read_piece(&mut self, piece_index: usize) -> io::Result<Vec<u8>> {
        let expected = self.expected_piece_size(piece_index)?;
        let start = (piece_index as u64) * self.piece_length;
        let spans = self.map_range(start, expected)?;

        let mut out = vec![0u8; expected as usize];
        let mut cursor = 0usize;

        for span in spans {
            let chunk_len = span.length as usize;
            let file = &mut self.files[span.file_index].handle;
            file.seek(SeekFrom::Start(span.file_offset))?;
            file.read_exact(&mut out[cursor..cursor + chunk_len])?;
            cursor += chunk_len;
        }
        Ok(out)
    }

    /// Reads an arbitrary byte range from one logical file inside the torrent.
    /// Used directly by Step 5's `127.0.0.1` HTTP Range streaming server!
    pub fn read_file_range(
        &mut self,
        file_index: usize,
        file_offset: u64,
        length: u64,
    ) -> io::Result<Vec<u8>> {
        let open = self.files.get_mut(file_index).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "file index out of range")
        })?;
        let end = file_offset
            .checked_add(length)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "range overflow"))?;
        if end > open.length {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "read range exceeds file length",
            ));
        }

        let mut buf = vec![0u8; length as usize];
        open.handle.seek(SeekFrom::Start(file_offset))?;
        open.handle.read_exact(&mut buf)?;
        Ok(buf)
    }

    /// Flushes all open file handles to the OS.
    pub fn flush_all(&mut self) -> io::Result<()> {
        for f in &mut self.files {
            f.handle.flush()?;
        }
        Ok(())
    }

    /// Returns the resolved disk path of file `file_index`.
    pub fn file_path(&self, file_index: usize) -> Option<&Path> {
        self.files.get(file_index).map(|f| f.path.as_path())
    }

    /// Maps a byte range inside the concatenated torrent stream into per-file spans.
    pub fn map_range(&self, start: u64, length: u64) -> io::Result<Vec<FileSpan>> {
        let bounds: Vec<(u64, u64)> = self
            .files
            .iter()
            .map(|f| (f.torrent_offset, f.length))
            .collect();
        map_range_to_files(&bounds, self.total_length, start, length)
    }

    fn expected_piece_size(&self, piece_index: usize) -> io::Result<u64> {
        if piece_index >= self.piece_count {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "piece index out of range",
            ));
        }
        let start = (piece_index as u64)
            .checked_mul(self.piece_length)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "piece offset overflow"))?;
        let remaining = self
            .total_length
            .checked_sub(start)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "piece out of bounds"))?;
        Ok(remaining.min(self.piece_length))
    }
}

/// Pure offset-mapping helper: splits `(start, length)` across `(file_offset, file_length)` entries.
pub fn map_range_to_files(
    file_bounds: &[(u64, u64)],
    total_length: u64,
    start: u64,
    length: u64,
) -> io::Result<Vec<FileSpan>> {
    let end = start
        .checked_add(length)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "range overflow"))?;
    if end > total_length {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "range exceeds total torrent length",
        ));
    }

    let mut spans = Vec::new();
    let mut remaining = length;
    let mut cursor = start;

    for (idx, &(file_start, file_len)) in file_bounds.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        if file_len == 0 {
            continue;
        }
        let file_end = file_start
            .checked_add(file_len)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file bound overflow"))?;
        if cursor >= file_start && cursor < file_end {
            let file_offset = cursor - file_start;
            let available = file_end - cursor;
            let take = remaining.min(available);
            spans.push(FileSpan {
                file_index: idx,
                file_offset,
                length: take,
            });
            cursor += take;
            remaining -= take;
        }
    }

    if remaining != 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "range could not be mapped completely to files",
        ));
    }
    Ok(spans)
}

fn validate_safe_component(part: &str) -> io::Result<()> {
    if part.is_empty()
        || part == "."
        || part == ".."
        || part.contains('/')
        || part.contains('\\')
        || part.contains('\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("unsafe path component rejected: '{part}'"),
        ));
    }
    let bytes = part.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("drive-prefix path rejected: '{part}'"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::torrent::metadata::metainfo::{InfoHash, TorrentFile};
    use crate::torrent::verification::sha1_digest;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("bytorrent_{label}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn maps_single_piece_spanning_three_files() {
        let bounds = [(0, 140), (140, 200), (340, 100)];
        let spans = map_range_to_files(&bounds, 440, 100, 300).unwrap();
        assert_eq!(
            spans,
            vec![
                FileSpan { file_index: 0, file_offset: 100, length: 40 },
                FileSpan { file_index: 1, file_offset: 0, length: 200 },
                FileSpan { file_index: 2, file_offset: 0, length: 60 },
            ]
        );
    }

    #[test]
    fn writes_reads_verifies_multi_file_pieces() {
        let dir = unique_temp_dir("multifile");
        let payload: Vec<u8> = (0..150u8).collect(); // 2 pieces: 100 B + 50 B
        let meta = TorrentMetadata {
            info_hash: InfoHash([0; 20]),
            name: "sample_bundle".to_string(),
            announce: None,
            announce_list: vec![],
            piece_length: 100,
            piece_hashes: vec![sha1_digest(&payload[..100]), sha1_digest(&payload[100..])],
            files: vec![
                TorrentFile { path: vec!["sub".into(), "a.bin".into()], length: 40, offset: 0 },
                TorrentFile { path: vec!["b.bin".into()], length: 80, offset: 40 },
                TorrentFile { path: vec!["c.bin".into()], length: 30, offset: 120 },
            ],
            total_length: 150,
            private: false,
        };

        let mut disk = DiskStorage::open(&dir, &meta).unwrap();
        disk.write_piece(1, &payload[100..]).unwrap(); // out-of-order write!
        disk.write_piece(0, &payload[..100]).unwrap();
        disk.flush_all().unwrap();

        assert_eq!(disk.read_piece(0).unwrap(), &payload[..100]);
        assert_eq!(disk.read_piece(1).unwrap(), &payload[100..]);
        assert_eq!(disk.read_file_range(0, 0, 40).unwrap(), &payload[0..40]);
        assert_eq!(disk.read_file_range(1, 0, 80).unwrap(), &payload[40..120]);
        assert_eq!(disk.read_file_range(2, 0, 30).unwrap(), &payload[120..150]);

        drop(disk);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blocks_path_traversal_on_open() {
        let dir = unique_temp_dir("traversal");
        let meta = TorrentMetadata {
            info_hash: InfoHash([0; 20]),
            name: "evil".to_string(),
            announce: None,
            announce_list: vec![],
            piece_length: 100,
            piece_hashes: vec![[0; 20]],
            files: vec![TorrentFile {
                path: vec!["..".into(), "escape.txt".into()],
                length: 10,
                offset: 0,
            }],
            total_length: 10,
            private: false,
        };
        assert!(DiskStorage::open(&dir, &meta).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
