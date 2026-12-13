//! Even a memory-only commit can enter the media layer under the writer.
use std::sync::Arc;

use worth_home::{CommitOutcome, ForkNote, Home};
use worth_relational::{DurabilityPolicy, ObservationRevision, MAIN};
use worth_store::{RamDisk, SharedCachePool, StorageBudgetEnvelope};
use worth_value::Timestamp;

use super::fixture::{clock, config, label, schema};
use super::gates::{spawn, Gate, Gated, GatedMedia};

#[test]
fn a_report_can_replace_the_revision_while_the_memory_only_wal_spills() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalAppend, &gate);
    // No tail reservation: even this small commit must spill synchronously.
    let budget = StorageBudgetEnvelope::new(64 << 20, 16 << 20, 16 << 20, 0).unwrap();
    let cfg = config(&clock()).cache_pool(SharedCachePool::new(budget));
    let home = Home::open_shared(media, schema(), cfg).unwrap().0;
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let mut tx = home.begin(branch, None).unwrap();
    let subject = label(&mut tx, "worker", 1);
    let slot = Arc::new(ObservationRevision::new("cell.health", subject, 1));
    tx.require_observation(&slot, Timestamp::from_unix_micros(2_000_000))
        .unwrap();

    gate.arm();
    let mut publishing = spawn(move || home.commit(tx));
    gate.await_parked();
    spawn(move || slot.advance(2))
        .finish("report during WAL spill")
        .unwrap();
    assert!(!publishing.finished());
    gate.release();
    assert!(matches!(
        publishing.finish("commit after spill"),
        CommitOutcome::Committed(_)
    ));
}
