//! Hub fanout, oversized single-record history, and real Relational `REG8`
//! adjacency continuation traversal helpers for Scenario S2.
use crate::process::application::historical_cursors::make_rows;
use worth_execution::ExecutionRequest;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::transactions::{RecordRef, WorkerIntentBatch};
use worth_runtime_world::facade::HistoricalBasisRow;

pub(super) const HUB_FANOUT: usize = 1024;
pub(super) const HUB_TIGHT_POOL_BYTES: u64 = 16 * 1024;
const HOT_RECORD_VERSIONS: usize = 140;

pub(super) fn build_oversized_single_record_rows(
    seed: u64,
    budget_bytes: u64,
) -> Vec<HistoricalBasisRow> {
    let mut rows = make_rows(24, &format!("s2-{seed}"), 8, 96);
    rows[0].history_versions = (0..HOT_RECORD_VERSIONS)
        .map(|v| format!("s2-{seed}-hot-v{v:04}-{}", "h".repeat(112)).into_bytes())
        .collect();
    let single_record_history_bytes: u64 = rows[0]
        .history_versions
        .iter()
        .map(|v| v.len() as u64)
        .sum();
    assert!(
        single_record_history_bytes > budget_bytes,
        "S2 single-record version history ({single_record_history_bytes} B) must exceed budget ({budget_bytes} B)"
    );
    rows
}

pub(super) fn build_hub_fanout(
    rt: &worth_relational::facade::runtime::RelationalRuntime,
    exec: &ExecutionRequest<'_, '_>,
    main: &BranchId,
) -> (EntityId, Vec<EntityId>, Vec<RelationId>) {
    // Place the hub vertex alone in PartitionId(3) and its 1024 distinct leaf
    // targets in PartitionId(4) so the hub's own REG8 ChunkHeadImage stays tiny
    // while its outgoing adjacency spills across multiple REG8 continuation pages!
    let hub_out = crate::workload::commit(
        rt,
        exec,
        main,
        super::s2_placement::create_in_partition(1, 3, 0),
    )
    .unwrap();
    let RecordRef::Entity(hub) = hub_out.changed_records[0] else {
        panic!("hub")
    };
    rt.snapshots().release_snapshot(&hub_out.snapshot).unwrap();
    let mut leaves = Vec::with_capacity(HUB_FANOUT);
    for chunk in 0..4usize {
        let mut create_batch = WorkerIntentBatch::new(format!("s2-leaves-{chunk}"));
        for j in 0..(HUB_FANOUT / 4) {
            let idx = chunk * (HUB_FANOUT / 4) + j;
            create_batch
                .intents
                .extend(super::s2_placement::create_in_partition(10 + idx, 4, 0).intents);
        }
        let leaf_out = crate::workload::commit(rt, exec, main, create_batch).unwrap();
        for r in &leaf_out.changed_records {
            if let RecordRef::Entity(e) = *r {
                leaves.push(e);
            }
        }
        rt.snapshots().release_snapshot(&leaf_out.snapshot).unwrap();
    }
    assert_eq!(leaves.len(), HUB_FANOUT);
    let mut expected_rels = Vec::with_capacity(HUB_FANOUT);
    for chunk in 0..4usize {
        let mut rel_batch = WorkerIntentBatch::new(format!("s2-fanout-{chunk}"));
        for j in 0..(HUB_FANOUT / 4) {
            let idx = chunk * (HUB_FANOUT / 4) + j;
            rel_batch
                .intents
                .extend(crate::batches::relate(hub, leaves[idx], 1000 + idx).intents);
        }
        let rel_out = crate::workload::commit(rt, exec, main, rel_batch).unwrap();
        for r in &rel_out.changed_records {
            if let RecordRef::Relation(rel_id) = *r {
                expected_rels.push(rel_id);
            }
        }
        rt.snapshots().release_snapshot(&rel_out.snapshot).unwrap();
    }
    assert_eq!(expected_rels.len(), HUB_FANOUT);
    expected_rels.sort_unstable();
    (hub, leaves, expected_rels)
}

pub(super) fn assert_hub_continuation_traversal(
    rt: &worth_relational::facade::runtime::RelationalRuntime,
    main: &BranchId,
    hub: EntityId,
    expected_rels: &[RelationId],
    require_cold: bool,
) {
    let (mut traversed, cont_pages, decoded_bytes, peak_charged, evictions, was_resident) = rt
        .certification_scan_hub_adjacency_continuation(main, hub, KindId(2), HUB_TIGHT_POOL_BYTES);
    if require_cold {
        assert!(
            !was_resident,
            "S2 Directory hub region must stay cold during continuation traversal"
        );
    }
    traversed.sort_unstable();
    assert_eq!(traversed, expected_rels);
    assert!(
        cont_pages > 1,
        "S2 hub adjacency must spill across multiple REG8 continuation pages: {cont_pages}"
    );
    assert!(
        decoded_bytes > HUB_TIGHT_POOL_BYTES,
        "S2 hub adjacency ({decoded_bytes} B) <= tight budget ({HUB_TIGHT_POOL_BYTES} B)"
    );
    assert!(
        peak_charged <= HUB_TIGHT_POOL_BYTES && evictions > 0,
        "S2 hub paging: peak={peak_charged} evictions={evictions}"
    );
}

pub(super) fn prepare_in_partition(
    rt: &worth_relational::facade::runtime::RelationalRuntime,
    exec: &ExecutionRequest<'_, '_>,
    step: usize,
    partition: u32,
) -> (
    worth_relational::facade::mvcc::PreparedRelationalCommitCandidate,
    worth_relational::facade::branch::AdmittedRelationalBranchBasis,
) {
    let (_, basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
    let mut tx = rt
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    tx.push_batch(
        super::s2_placement::create_in_partition(step, partition, 0),
        exec.allocation_policy(),
    )
    .unwrap();
    let prep = rt.prepare_branch_transaction(exec, tx).unwrap();
    (prep, basis)
}
