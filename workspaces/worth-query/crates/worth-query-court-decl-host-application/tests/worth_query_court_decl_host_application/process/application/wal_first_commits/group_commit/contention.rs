//! Sixteen OS threads contending for one ordered journal on a real
//! Directory World Home: tail appenders that name no position, and
//! compare-and-set writers that retry a stale position after its refusal.
//!
//! Every run starts its writers together on a barrier and bounds each
//! round by a 15 second watchdog that is also every publication's
//! deadline, so a stalled cohort fails as `WriterBusy` instead of hanging.
//! After the last round the Home closes and reopens, and every committed
//! position must hold exactly the payload its receipt acknowledged.
mod cas;
mod tail;

use super::super::open;
use super::journal;
use crate::media_case::with_world_serving;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    OrderedJournalEntry, PhysicalMutationDeadline, ServingPhysicalRuntime,
};
use worth_store_application::StoreCommitDurability;

const THREADS: usize = 16;
const COMMITS_PER_THREAD: usize = 25;
const WATCHDOG: Duration = Duration::from_secs(15);

/// The journal every writer contends for.
const CONTENDED: usize = 0;

/// Recognizable bytes, distinct per round, writer and commit.
fn payload(round: usize, writer: usize, commit: usize) -> Vec<u8> {
    let tag = (round * THREADS * COMMITS_PER_THREAD + writer * COMMITS_PER_THREAD + commit) as u64;
    let mut bytes = b"gap-013d".to_vec();
    bytes.extend(tag.to_le_bytes());
    bytes.extend((0..80_u64).map(|index| (tag.wrapping_mul(31) + index) as u8));
    bytes
}

/// One round's watchdog: the instant its writers must all have finished.
#[derive(Clone, Copy)]
struct Watchdog {
    expires: Instant,
}

impl Watchdog {
    fn start() -> Self {
        Self {
            expires: Instant::now() + WATCHDOG,
        }
    }

    /// The deadline of a publication starting now: whatever remains of the
    /// round, so no publication outlives the watchdog.
    fn deadline(self) -> PhysicalMutationDeadline {
        PhysicalMutationDeadline::after_milliseconds(self.remaining_millis()).unwrap()
    }

    fn remaining_millis(self) -> u64 {
        let remaining = self.expires.saturating_duration_since(Instant::now());
        u64::try_from(remaining.as_millis())
            .unwrap_or(u64::MAX)
            .max(1)
    }

    fn assert_met(self, round: usize, started: Instant) -> Duration {
        let elapsed = started.elapsed();
        assert!(
            Instant::now() <= self.expires,
            "round {round} overran the {WATCHDOG:?} watchdog: {elapsed:?}"
        );
        elapsed
    }
}

/// The payload each committed position acknowledged.
type Acknowledged = BTreeMap<u64, (OrderedJournalEntry, Vec<u8>)>;

/// Records one round's receipts, refusing a position acknowledged twice.
fn acknowledge(acknowledged: &mut Acknowledged, receipts: Vec<(OrderedJournalEntry, Vec<u8>)>) {
    for (entry, bytes) in receipts {
        let previous = acknowledged.insert(entry.position(), (entry, bytes));
        assert!(
            previous.is_none(),
            "position {} was acknowledged twice",
            entry.position()
        );
    }
}

/// The acknowledged positions are exactly `1..=expected`, and the live head
/// is the last of them.
fn assert_contiguous(serving: &ServingPhysicalRuntime, acknowledged: &Acknowledged, expected: u64) {
    let positions: Vec<u64> = acknowledged.keys().copied().collect();
    assert_eq!(
        positions.len() as u64,
        expected,
        "every commit acknowledged"
    );
    assert!(
        positions.iter().copied().eq(1..=expected),
        "acknowledged positions are contiguous from 1"
    );
    let head = serving.ordered_journal(journal(CONTENDED)).unwrap().head();
    assert_eq!(head.unwrap().map(|entry| entry.position()), Some(expected));
}

/// Opens a fresh Home, runs `rounds` under the contention body, then closes,
/// reopens and verifies every acknowledged payload from durable state.
fn contend(
    location: &Path,
    rounds: usize,
    mut round: impl FnMut(&ServingPhysicalRuntime, usize) -> Vec<(OrderedJournalEntry, Vec<u8>)>,
) -> Acknowledged {
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let home = open(location, durability, true, &execution);
    home.home.checkpoint(&execution).expect("Home checkpoint");
    let mut acknowledged = Acknowledged::new();
    with_world_serving(&home, |serving| {
        for index in 0..rounds {
            acknowledge(&mut acknowledged, round(serving, index));
            let expected = ((index + 1) * THREADS * COMMITS_PER_THREAD) as u64;
            assert_contiguous(serving, &acknowledged, expected);
            // Bound the WAL between rounds; no writer is in flight here.
            super::super::physical_checkpoint(serving, 0x40 + index as u8);
        }
    });
    crate::durable_run::world::close(home, &execution);
    let reopened = open(location, durability, false, &execution);
    with_world_serving(&reopened, |serving| {
        let contended = serving.ordered_journal(journal(CONTENDED)).unwrap();
        let last = acknowledged.keys().next_back().copied();
        assert_eq!(contended.head().unwrap().map(|e| e.position()), last);
        for (position, (entry, bytes)) in &acknowledged {
            let durable = contended.read(*position, 1 << 20).unwrap();
            assert_eq!(durable.bytes(), bytes.as_slice(), "position {position}");
            assert_eq!(durable.entry().payload_sha256(), entry.payload_sha256());
            assert_eq!(durable.entry().payload_bytes(), entry.payload_bytes());
        }
    });
    crate::durable_run::world::close(reopened, &execution);
    acknowledged
}
