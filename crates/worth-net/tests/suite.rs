//! The declared report application has its own integration suite.
//! Run `cargo nextest run --manifest-path crates/worth-net/tests/suite/heartbeat/Cargo.toml`.
#![forbid(unsafe_code)]
mod suite {
    mod bank;
    mod daemon;
    mod delivery;
    mod formal_vectors;
    mod keys;
    mod memory;
    mod records;
    mod transport;
    mod work;
}
