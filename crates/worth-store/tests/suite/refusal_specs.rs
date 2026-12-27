//! Every storage refusal maps to one stable spec row: a distinct
//! SCREAMING_SNAKE code, an HTTP error status, a fix hint, and an S8-safe
//! posture.

use std::collections::BTreeSet;
use std::io;

use worth_store::{BudgetResource, Error, MediaOp};

use crate::home;

/// Pairs one sample of every variant with the arm it must take. The arms
/// form an exhaustive match, so a new variant does not compile here until
/// it has a sample.
macro_rules! every_variant {
    ($($pattern:pat => $sample:expr,)*) => {
        fn every_variant() -> Vec<(&'static str, Error)> {
            vec![$((stringify!($pattern), $sample)),*]
        }

        fn arm(error: &Error) -> &'static str {
            match error {
                $($pattern => stringify!($pattern),)*
            }
        }
    };
}

every_variant! {
    Error::Media { .. } => Error::Media {
        op: MediaOp::Sync,
        name: "wal/0".into(),
        kind: io::ErrorKind::Other,
        detail: "device gone".into(),
    },
    Error::NotFound { .. } => Error::NotFound { name: "manifest".into() },
    Error::InvalidName { .. } => Error::InvalidName { name: "../x".into(), reason: "escapes" },
    Error::WriterLocked => Error::WriterLocked,
    Error::Crashed => Error::Crashed,
    Error::Corrupt { .. } => Error::Corrupt { name: "wal/0".into(), offset: 7, reason: "crc" },
    Error::UnsupportedFormat { .. } => Error::UnsupportedFormat {
        name: "manifest".into(), expected: *b"WRSTMAN3", found: *b"WRSTMAN2",
    },
    Error::ForeignHome { .. } => Error::ForeignHome { expected: home(1), found: home(2) },
    Error::DirectoryOccupied => Error::DirectoryOccupied,
    Error::BackupIndeterminate { .. } => Error::BackupIndeterminate { id: worth_store::BackupId::from_bytes([0; 64]) },
    Error::SeedOverHistory => Error::SeedOverHistory,
    Error::ReadOnlySnapshot => Error::ReadOnlySnapshot,
    Error::InvalidConfig { .. } => Error::InvalidConfig { reason: "zero frames" },
    Error::BudgetExceeded { .. } => Error::BudgetExceeded {
        resource: BudgetResource::Dirty,
        requested: 9,
        limit: 8,
    },
    Error::CacheSaturated { .. } => Error::CacheSaturated { shard: 0, probes: 4 },
    Error::StaleGeneration { .. } => Error::StaleGeneration { slot: 1, presented: 1, current: 2 },
    Error::PageMissing { .. } => Error::PageMissing { slot: 1, generation: 1 },
    Error::TooLarge { .. } => Error::TooLarge { bytes: 9, limit: 8 },
    Error::ForeignCommit => Error::ForeignCommit,
    Error::CheckpointAhead { .. } => Error::CheckpointAhead { through: 9, last: 8 },
    Error::CheckpointBehind { .. } => Error::CheckpointBehind { through: 1, checkpointed: 2 },
    Error::BlobMissing { .. } => Error::BlobMissing { blob: "b".into() },
    Error::ChunkCorrupt { .. } => Error::ChunkCorrupt { chunk: "c".into() },
    Error::LeaseMissing { .. } => Error::LeaseMissing { lease: 3 },
    Error::LeaseBusy => Error::LeaseBusy,
    Error::SeekBeforeStart => Error::SeekBeforeStart,
    Error::PinRefused { .. } => Error::PinRefused { reason: "unpinned" },
    Error::Poisoned => Error::Poisoned,
    Error::FullSyncUnavailable { .. } => Error::FullSyncUnavailable { name: "wal/0".into() },
    Error::ArchiveBehind=>Error::ArchiveBehind,
    Error::ArchivePressure=>Error::ArchivePressure,
    Error::ArchiveState=>Error::ArchiveState,
    Error::ArchiveDiverged=>Error::ArchiveDiverged,
    Error::ArchiveLimit{..}=>Error::ArchiveLimit{required:7},
    Error::OutsideCoverage=>Error::OutsideCoverage,
    Error::ReplicaRole => Error::ReplicaRole,
    Error::Exhausted => Error::Exhausted,
}

#[test]
fn every_sample_takes_its_own_arm() {
    for (pattern, error) in every_variant() {
        assert_eq!(arm(&error), pattern);
    }
}

#[test]
fn spec_codes_are_distinct_screaming_snake_identifiers() {
    let samples = every_variant();
    let codes: BTreeSet<&str> = samples.iter().map(|(_, error)| error.spec().code).collect();
    assert_eq!(codes.len(), samples.len(), "two variants share a code");
    for code in codes {
        assert!(code.starts_with("STORE_"), "{code}");
        assert!(
            code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'),
            "{code}"
        );
    }
}

#[test]
fn spec_rows_carry_an_http_error_status_and_a_fix_hint() {
    for (pattern, error) in every_variant() {
        let spec = error.spec();
        assert!((400..=599).contains(&spec.http_status), "{pattern}");
        assert!(spec.fix_hint.ends_with('.'), "{pattern}: {}", spec.fix_hint);
    }
}

const RULINGS: &str =
    include_str!("../../../../proofs/lean/HostSoundness/RefusalNonInterference.lean");

/// The codes of this crate that the refusal model rules safe to tell.
fn adjudicated() -> BTreeSet<&'static str> {
    let table = RULINGS.split_once("def adjudicated ").unwrap().1;
    let table = table.split_once(")]").unwrap().0;
    let codes = table.split('"').skip(1).step_by(2);
    codes.filter(|code| code.starts_with("STORE_")).collect()
}

#[test]
fn every_storage_refusal_is_s8_safe_and_ruled_on() {
    for (pattern, error) in every_variant() {
        assert!(error.spec().s8_oracle_safe, "{pattern}");
    }
    let codes: BTreeSet<&str> = every_variant()
        .iter()
        .map(|(_, error)| error.spec().code)
        .collect();
    assert_eq!(codes, adjudicated());
}

#[test]
fn only_transient_storage_refusals_are_retryable() {
    let retryable: Vec<&str> = every_variant()
        .into_iter()
        .filter(|(_, error)| error.spec().retryable)
        .map(|(_, error)| error.spec().code)
        .collect();
    assert_eq!(
        retryable,
        [
            "STORE_WRITER_LOCKED",
            "STORE_BUDGET_EXCEEDED",
            "STORE_CACHE_SATURATED",
            "STORE_LEASE_BUSY"
        ]
    );
}
