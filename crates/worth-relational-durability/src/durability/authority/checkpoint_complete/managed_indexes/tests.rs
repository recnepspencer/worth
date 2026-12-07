//! Which prior managed-index entries the next checkpoint carries: only those
//! at a live branch's exact current position, whether or not the capture
//! encoded anything, so superseded roots and deleted branches stop pinning
//! their chunks.
use super::*;
use worth_relational_contracts::internal_port::history::data::coordinates::{BranchId, CommitId};
use worth_relational_contracts::internal_port::identity::data::primitives::PartitionId;
use worth_relational_contracts::internal_port::schema::data::SchemaVersionId;

fn chunk(seed: u8) -> Locator {
    Locator {
        sha256: [seed; 32],
        length: 64,
    }
}

/// `branch` at `commit`; distinct roots have distinct lineages.
fn position(branch: &str, commit: u64, lineage: u8) -> ManagedIndexCheckpointPosition {
    ManagedIndexCheckpointPosition {
        branch: BranchId(branch.into()),
        commit: CommitId(commit),
        version: commit,
        schema: SchemaVersionId(1),
        branch_incarnation: 1,
        branch_lineage: [lineage; 32],
    }
}

fn entry(position: ManagedIndexCheckpointPosition, scope: u64, chunks: &[u8]) -> Entry {
    Entry {
        program: [7; 32],
        scope: EntityId::new(PartitionId::main(), scope, 1),
        position,
        chunks: chunks.iter().copied().map(chunk).collect(),
    }
}

/// The prior entries carried beside `encoded`, every prior chunk still
/// selected by the destination.
fn carry(
    prior: &[Entry],
    live: &[ManagedIndexCheckpointPosition],
    encoded: &[Entry],
) -> Vec<Entry> {
    let live = live
        .iter()
        .map(|position| (position.branch_lineage, position.clone()))
        .collect();
    let current = prior
        .iter()
        .flat_map(|entry| entry.chunks.iter().copied())
        .collect();
    let covered = encoded.iter().map(Entry::key).collect();
    carried(prior, covered, &live, &current).cloned().collect()
}

#[test]
fn a_cold_capture_carries_only_the_live_heads_entry() {
    // The prior checkpoint selected main at C1 and C3 (history still observed
    // C1) and a branch since deleted. After a cold reopen nothing is encoded.
    let superseded = entry(position("main", 1, 1), 1, &[1, 2]);
    let head = entry(position("main", 3, 3), 1, &[3, 4]);
    let deleted = entry(position("gone", 2, 9), 1, &[5]);
    let prior = [superseded, head.clone(), deleted];

    assert_eq!(carry(&prior, &[position("main", 3, 3)], &[]), [head]);
}

#[test]
fn a_moved_head_carries_no_prior_entry_beside_its_new_image() {
    // Main advanced from C3 to C5; the capture encoded C5's image.
    let prior = [entry(position("main", 3, 3), 1, &[3, 4])];
    let encoded = [entry(position("main", 5, 5), 1, &[6])];

    assert!(carry(&prior, &[position("main", 5, 5)], &encoded).is_empty());
}

#[test]
fn an_unopened_scope_at_the_live_head_is_carried_once_beside_an_encoded_one() {
    let head = position("main", 3, 3);
    let encoded = [entry(head.clone(), 1, &[3])];
    let unopened = entry(head.clone(), 2, &[4, 5]);
    // Neither the encoded identity nor a repeat of the unopened one is
    // carried again.
    let prior = [
        entry(head.clone(), 1, &[3]),
        unopened.clone(),
        unopened.clone(),
    ];

    assert_eq!(carry(&prior, &[head], &encoded), [unopened]);
}

#[test]
fn an_entry_missing_a_destination_chunk_is_not_carried() {
    let head = position("main", 3, 3);
    let prior = [entry(head.clone(), 1, &[3, 4])];
    let live = [(head.branch_lineage, head)].into_iter().collect();
    let current = [chunk(3)].into_iter().collect();

    assert_eq!(carried(&prior, BTreeSet::new(), &live, &current).count(), 0);
}
