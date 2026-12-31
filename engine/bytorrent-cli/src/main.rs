// Desktop CLI runner and future multi-link simulator (M4–M7).
// Lets us test `bytorrent-core` quickly on PC without rebuilding the Android app.

#[tokio::main]
async fn main() {
    println!("ByTorrent CLI starting — {}", bytorrent_core::engine_version());
}
