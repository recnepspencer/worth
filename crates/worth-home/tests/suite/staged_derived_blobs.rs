//! A commit's derived blobs wait in memory until a cut admits it. A
//! refusal (a record one WAL frame cannot carry, a moved head, a stale
//! observation) leaves every file of the home as it was, on a clean reopen
//! as on a home already writing; a preview refuses the oversized record
//! exactly as the commit does. An admitted commit stores its blobs before
//! the record that names them.

mod durable;
mod grouped;

use std::collections::BTreeMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_authz::FieldPolicy;
use worth_home::{CommitOutcome, Home};
use worth_id::EntityId;
use worth_relational::{
    AspectDecl, ConflictReason, DerivedDecl, DerivedOutput, Error, ObservationRevision, Schema, Tx,
    MAIN,
};
use worth_store::{BlobId, Error as StoreError, Media, RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp, Value};

use super::fixture::{clock, config, principal, LABEL, LENGTH, NODE, SCOPE};

/// The largest record one WAL frame carries: 16 MiB, as the store's frame
/// format fixes it.
const FRAME_LIMIT: u64 = 16 << 20;

/// What `name`'s derived blob holds.
pub(super) fn derived(name: &str) -> Vec<u8> {
    format!("derived from {}", &name[..name.len().min(16)]).into_bytes()
}

/// The id the store gives `bytes`: their SHA-256.
pub(super) fn blob_of(name: &str) -> BlobId {
    BlobId::from_bytes(Sha256::digest(derived(name)).into())
}

/// `LABEL` is `[name: Text]`; `LENGTH` is a blob derived from it.
pub(super) fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::new(LENGTH, &[LABEL], |_, inputs| {
            let name = match inputs[0].and_then(|fields| fields.first()) {
                Some(Value::Text(name)) => name.to_string(),
                _ => String::new(),
            };
            Ok(DerivedOutput::Blob(derived(&name)))
        }))
        .build()
        .unwrap()
}

pub(super) fn open(disk: &RamDisk, time: &Arc<ManualClock>) -> Home {
    Home::open(RamMedia::new(disk), schema(), config(time))
        .unwrap()
        .0
}

/// A home on `disk` reopened clean: it has written nothing yet.
fn reopened(disk: &RamDisk, time: &Arc<ManualClock>) -> Home {
    open(disk, time).close().unwrap();
    open(disk, time)
}

pub(super) fn name(tx: &mut Tx, name: &str) -> EntityId {
    let node = tx.create(NODE, 0, SCOPE).unwrap();
    tx.put(node, LABEL, vec![Value::text(name)]).unwrap();
    node
}

/// Seventeen nodes named by a MiB each: a record past one frame.
fn oversized(home: &Home) -> Tx {
    let mut tx = home.begin(MAIN, None).unwrap();
    for n in 0..17 {
        name(&mut tx, &format!("{n:016}{}", "x".repeat(1 << 20)));
    }
    tx
}

fn oversized_blob() -> BlobId {
    blob_of(&format!("{:016}", 0))
}

/// Every file of `disk` and its bytes.
pub(super) fn image(disk: &RamDisk) -> BTreeMap<String, Vec<u8>> {
    fn walk(media: &RamMedia, disk: &RamDisk, dir: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in media.list(dir).unwrap() {
            let path = match dir {
                "" => entry,
                _ => format!("{dir}/{entry}"),
            };
            match disk.contents(&path) {
                Some(bytes) => drop(out.insert(path, bytes)),
                None => walk(media, disk, &path, out),
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(&RamMedia::new(disk), disk, "", &mut files);
    files
}

/// Commits `tx`, which must be refused as `refused` says, and checks the
/// refusal wrote nothing: no media write of any kind, every file as it
/// was, and the blob `unstored` absent from the store.
fn refuse(
    (home, disk): (&Home, &RamDisk),
    tx: Tx,
    refused: impl FnOnce(&Error) -> bool,
    unstored: BlobId,
) {
    let (files, counted) = (image(disk), home.media_counters());
    let outcome = home.commit(tx);
    assert!(
        matches!(&outcome, CommitOutcome::ProvenNoEffect(error) if refused(error)),
        "{outcome:?}"
    );
    let m = home.media_counters();
    let writes = |m: worth_store::MediaCounterSnapshot| {
        let syncs = m.syncs();
        (
            m.writes,
            m.write_bytes,
            syncs,
            m.atomic_replaces,
            m.truncations,
            m.removals,
        )
    };
    assert_eq!(writes(m), writes(counted));
    assert!(image(disk) == files, "a refused commit changed a file");
    assert!(!home.blobs().contains(unstored).unwrap());
}

fn too_large(error: &Error) -> bool {
    matches!(error, Error::Store(StoreError::TooLarge { bytes, limit: FRAME_LIMIT }) if *bytes > FRAME_LIMIT)
}

/// A labelled node whose commit relies on an observation replaced before
/// it is decided.
fn stale(home: &Home, label: &str) -> Tx {
    let slot = Arc::new(ObservationRevision::new("health", principal(2), 1));
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.require_observation(&slot, Timestamp::from_unix_micros(5_000_000))
        .unwrap();
    name(&mut tx, label);
    slot.advance(2).unwrap();
    tx
}

fn unavailable(error: &Error) -> bool {
    matches!(
        error,
        Error::Conflict(ConflictReason::ObservationUnavailable)
    )
}

#[test]
fn a_preview_refuses_a_record_past_one_frame_with_the_size_its_commit_is_refused_with() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopened(&disk, &time);
    let files = image(&disk);
    let previewed = match home.preview_commit(oversized(&home)) {
        Ok(_) => panic!("a preview admitted a record past one frame"),
        Err(Error::Store(StoreError::TooLarge { bytes, limit })) => (bytes, limit),
        Err(other) => panic!("{other:?}"),
    };
    assert_eq!(previewed.1, FRAME_LIMIT);
    assert!(previewed.0 > FRAME_LIMIT);
    match home.commit(oversized(&home)) {
        CommitOutcome::ProvenNoEffect(Error::Store(StoreError::TooLarge { bytes, limit })) => {
            assert_eq!((bytes, limit), previewed);
        }
        other => panic!("{other:?}"),
    }
    assert!(image(&disk) == files, "a refused commit changed a file");
    assert!(!home.blobs().contains(oversized_blob()).unwrap());
}

#[test]
fn refusals_after_sealing_leave_every_file_of_a_clean_reopen_as_it_was() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = reopened(&disk, &time);
    let files = image(&disk);
    refuse(
        (&home, &disk),
        oversized(&home),
        too_large,
        oversized_blob(),
    );
    let tx = stale(&home, "observed");
    refuse((&home, &disk), tx, unavailable, blob_of("observed"));
    // Nothing was reserved: the next open is still the same clean epoch.
    let epoch = home.epoch();
    drop(home);
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&time)).unwrap();
    assert_eq!((home.epoch(), report.writer_active), (epoch, false));
    drop(home);
    assert!(image(&disk) == files, "a clean reopen changed a file");
}

#[test]
fn refusals_after_sealing_leave_every_file_of_a_writing_home_as_it_was() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, &time);
    home.act(MAIN, |tx| Ok(name(tx, "first"))).unwrap();
    assert!(home.blobs().contains(blob_of("first")).unwrap());
    refuse(
        (&home, &disk),
        oversized(&home),
        too_large,
        oversized_blob(),
    );
    let tx = stale(&home, "observed");
    refuse((&home, &disk), tx, unavailable, blob_of("observed"));
    // A head moved after the action fenced it.
    let mut fenced = home.begin(MAIN, None).unwrap();
    fenced
        .expect_head(&home.expected_head(MAIN).unwrap())
        .unwrap();
    name(&mut fenced, "fenced");
    home.act(MAIN, |tx| Ok(name(tx, "mover"))).unwrap();
    let moved = |error: &Error| matches!(error, Error::HeadMoved { .. });
    refuse((&home, &disk), fenced, moved, blob_of("fenced"));
    assert!(home.blobs().contains(blob_of("mover")).unwrap());
}
