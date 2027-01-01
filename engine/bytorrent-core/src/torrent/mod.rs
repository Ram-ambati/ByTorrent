// BitTorrent protocol & engine subsystems.
// Modules are wired up progressively across M5–M8.
pub mod discovery;
pub mod metadata;
pub mod pieces;
pub mod protocol;
pub mod resume;
pub mod scheduler;
pub mod storage;
pub mod trackers;
pub mod upload;
pub mod verification;
