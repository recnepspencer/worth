//! A commit under a continuous archive's hold records which blobs the hold
//! must keep. It knows them from the change it publishes, so it pays nothing
//! for the size of the record it logged.

use std::sync::Arc;

use cad_graph_court::{allocations_during, clock, config, Allocated, SCOPE};
use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, Schema, MAIN, SPILL_THRESHOLD_BYTES};
use worth_store::{
    ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits,
    Store,
};
use worth_value::{BlobRef, Value};

const PART: TableId = TableId::new(20);
const NOTES: SchemaAspectId = SchemaAspectId::new(20);
const ROWS: usize = 256;
const DRAWING: usize = 5 << 20;

fn schema() -> Schema {
    Schema::builder()
        .table(PART)
        .aspect(AspectDecl::fields(NOTES, PART, &[FieldPolicy::Open; 2]))
        .build()
        .unwrap()
}

fn archive() -> BackupArchive {
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    BackupArchive::on_media(media, DirectoryMode::CreateOnly).unwrap()
}

fn plan() -> ArchivePlan {
    ArchivePlan {
        archive_id: [4; 32],
        hold_bytes_cap: 256 << 20,
        max_frames_per_range: 16,
        request: BackupRequest {
            attempt: [5; 32],
            deployment: [2; 32],
            limits: RecoveryLimits::default(),
        },
    }
}

/// What a commit of [`ROWS`] long rows, one naming a blob, allocates and
/// the bytes it logs. A hold is charged for both.
fn commit(held: bool) -> (Allocated, u64) {
    let disk = RamDisk::new();
    let (home, _) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    let blob = home.blobs().put(&[7; DRAWING]).unwrap();
    let mut archive = archive();
    if held {
        let base = home.start_archive(&mut archive, plan(), [3; 32]).unwrap();
        Store::activate_archive(home.archive_control(), &base).unwrap();
    } else {
        home.checkpoint().unwrap();
    }
    let logged = home.media_counters();
    let (_, cost) = allocations_during(|| {
        home.act(MAIN, |tx| {
            for n in 0..ROWS {
                let part = tx.create(PART, 0, SCOPE)?;
                // Keep the physical WAL large even after block packing.
                let mut seed = n as u64;
                let text: String = (0..SPILL_THRESHOLD_BYTES - 8)
                    .map(|_| {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                        char::from(b'!' + (seed >> 58) as u8)
                    })
                    .collect();
                let drawing = match n {
                    0 => Value::blob(BlobRef::new(
                        blob.to_bytes(),
                        blob.to_bytes(),
                        DRAWING as u64,
                    )),
                    _ => Value::Int(0),
                };
                tx.put(part, NOTES, vec![Value::text(text), drawing])?;
            }
            Ok(())
        })
        .unwrap();
    });
    let wal = home.media_counters().since(&logged).write_bytes;
    if held {
        let status = Store::archive_status(home.archive_control()).unwrap();
        assert!(status.unwrap().held_bytes > DRAWING as u64 + (3 << 20));
    }
    (cost, wal)
}

#[test]
fn a_commit_under_an_archive_hold_never_decodes_what_it_logged() {
    let (free, wal) = commit(false);
    let (held, _) = commit(true);
    eprintln!("free={free:?} held={held:?} wal={wal}");
    assert!(wal > 3 << 20, "the record is long: {wal} bytes");
    let extra = held.bytes.saturating_sub(free.bytes);
    assert!(
        extra < wal / 8,
        "the hold cost {extra} bytes over a {wal}-byte record"
    );
}
