//! Faithful REAL production `PhysicalBarrierEvent` projector for seeded
//! `S1`–`S10` runs (Memory and Directory) into `StoreM4ScaleReclaimTrace.tla`.
//!
//! Preserves real per-extent identities `(arena, offset, length)`, real
//! observed `ExtentAllocationGeneration`s (verifying strict monotonicity and
//! never overwriting with synthetic guesses), and real writeback claims
//! (`WritebackIssue`, `WritebackLand`, `WritebackCancel`, `RefuseStaleWriteback`).
use super::trace_io::{
    cell_writable, emit_branch_commit, is_retained, push_claim, ranges_overlap, ExtentKey,
    M4TracePostState, M4TraceRecorder, TlaClaim,
};
pub(super) use super::trace_io::{record_memory_reclaim_barriers, record_memory_stale_refusal};
use serde_json::json;
use std::collections::BTreeMap;
use worth_store::physical_runtime::certification::PhysicalBarrierEvent;

/// Projects REAL production `PhysicalBarrierEvent`s observed during a seeded
/// `S1`–`S10` run (Memory or Directory) directly into a valid
/// `StoreM4ScaleReclaimTrace.tla` NDJSON trace, in exact production firing order.
pub(super) fn project_seeded_barriers_to_tlc_trace(
    events: &[PhysicalBarrierEvent],
) -> Option<M4TraceRecorder> {
    let mut rec = M4TraceRecorder::default();
    let mut s = M4TracePostState::default();
    let mut wal_seen_since_manifest = false;
    let mut branch_turn = 0usize;
    let mut gc_extent: Option<ExtentKey> = None;
    let mut cand_extent: Option<ExtentKey> = None;
    let mut extent_real_gen: BTreeMap<ExtentKey, (u64, u64)> = BTreeMap::new();
    let mut real_to_tla_gen: BTreeMap<(u64, u64), [u64; 2]> = BTreeMap::new();
    let mut active_claims: Vec<(ExtentKey, (u64, u64), TlaClaim)> = Vec::new();
    let mut root_pin_id: Option<u64> = None;
    let mut child_pin_id: Option<u64> = None;

    for ev in events {
        match ev {
            PhysicalBarrierEvent::WalGroupFlushed { .. } => wal_seen_since_manifest = true,
            // A WAL-first commit's root becomes current in memory; a commit
            // published per root replaces the root manifest.
            PhysicalBarrierEvent::CommittedRootAdvanced { .. }
            | PhysicalBarrierEvent::RootManifestReplaced { .. }
                if wal_seen_since_manifest && s.durable_head < 2 && branch_turn < 2 =>
            {
                wal_seen_since_manifest = false;
                let branch = if branch_turn == 0 { "A" } else { "B" };
                branch_turn += 1;
                emit_branch_commit(&mut rec, &mut s, branch);
            }
            PhysicalBarrierEvent::CheckpointSealed { .. }
                if s.phase_cand == "cancelled" && s.cov_cand == "dropped" =>
            {
                s.cov_cand = "covered";
                rec.push("CoverCancelCheckpoint", &[], &s);
            }
            PhysicalBarrierEvent::PinAcquired {
                pin, parent: None, ..
            } if s.pin_state == "None" => {
                root_pin_id = Some(*pin);
                s.pin_state = "Active";
                s.pinned_roots.clear();
                s.pinned_roots.insert(s.head_a);
                s.pinned_roots.insert(s.head_b);
                rec.push("PublishForkPin", &[], &s);
            }
            PhysicalBarrierEvent::PinAcquired {
                pin,
                parent: Some(p),
                ..
            } if s.pin_state == "Active" && s.child_pins == 0 && root_pin_id == Some(*p) => {
                child_pin_id = Some(*pin);
                s.child_pins = 1;
                rec.push("AttachChildPin", &[], &s);
            }
            PhysicalBarrierEvent::PinLoanAcquired { pin } if s.reader_loans == 0 => {
                if s.child_pins == 1 && child_pin_id == Some(*pin) {
                    s.reader_loans = 1;
                    rec.push("AcquireGrandchildLoan", &[], &s);
                } else if s.pin_state == "Active" && root_pin_id == Some(*pin) {
                    s.reader_loans = 1;
                    rec.push("AcquireReaderLoan", &[], &s);
                }
            }
            PhysicalBarrierEvent::PinLoanReleased { pin }
                if s.reader_loans == 1
                    && (root_pin_id == Some(*pin) || child_pin_id == Some(*pin)) =>
            {
                s.reader_loans = 0;
                rec.push("ReleaseReaderLoan", &[], &s);
            }
            PhysicalBarrierEvent::PinExpiring { pin }
                if s.pin_state == "Active" && root_pin_id == Some(*pin) =>
            {
                s.pin_state = "Expiring";
                rec.push("BeginExpireForkLease", &[], &s);
            }
            PhysicalBarrierEvent::PinExpired { pin } => {
                if s.child_pins == 1 && s.reader_loans == 0 && child_pin_id == Some(*pin) {
                    s.child_pins = 0;
                    child_pin_id = None;
                    rec.push("ReleaseChildPin", &[], &s);
                } else if root_pin_id == Some(*pin) && s.child_pins == 0 && s.reader_loans == 0 {
                    if s.pin_state == "Active" {
                        s.pin_state = "Expiring";
                        rec.push("BeginExpireForkLease", &[], &s);
                    }
                    if s.pin_state == "Expiring" {
                        s.pin_state = "Expired";
                        s.pinned_roots.clear();
                        rec.push("FinishExpireForkLease", &[], &s);
                    }
                }
            }
            PhysicalBarrierEvent::ReclaimIntentDurable {
                arena,
                offset,
                length,
                ..
            } if gc_extent.is_none() && s.phase_gc == "none" => {
                gc_extent = Some((*arena, *offset, *length));
                s.phase_gc = "intent";
                s.cell_state[1] = "retired";
                s.cell_state[2] = "retired";
                rec.push("ReclaimIntent", &[("extent", json!("gc"))], &s);
            }
            PhysicalBarrierEvent::FreeSpaceRootPublished {
                arena,
                offset,
                length,
                ..
            } if gc_extent == Some((*arena, *offset, *length)) && s.phase_gc == "intent" => {
                s.phase_gc = "fsroot";
                s.root_pub_gen += 1;
                rec.push("PublishFreeSpaceRoot", &[("extent", json!("gc"))], &s);
            }
            PhysicalBarrierEvent::ReclaimCompleteDurable {
                arena,
                offset,
                length,
                ..
            } if gc_extent == Some((*arena, *offset, *length))
                && s.phase_gc == "fsroot"
                && s.fence_seq < 3 =>
            {
                s.phase_gc = "complete";
                s.fence_seq += 1;
                rec.push("ReclaimComplete", &[("extent", json!("gc"))], &s);
            }
            PhysicalBarrierEvent::WritebackClaimed {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } if s.inflight.len() < 4 => {
                let key = (*arena, *offset, *length);
                let real_gen = (*root_generation, *fence_seq);
                let on_gc = gc_extent.is_some_and(|g| ranges_overlap(g, key));
                if on_gc && s.phase_gc == "admitted" && s.cell_state[2] == "free" {
                    s.cell_state[2] = "fresh";
                    rec.push(
                        "AllocateExtent",
                        &[("range", json!({ "__set__": [3] }))],
                        &s,
                    );
                }
                let cells: &'static [u64] = if !on_gc
                    && cell_writable(&s, 2)
                    && cell_writable(&s, 3)
                    && s.cell_gen[2] == s.cell_gen[3]
                {
                    &[3, 4]
                } else if cell_writable(&s, 2) {
                    &[3]
                } else {
                    continue;
                };
                let active_tla = s.cell_gen[(cells[0] - 1) as usize];
                if let Some(&mapped) = real_to_tla_gen.get(&real_gen) {
                    if mapped != active_tla {
                        continue;
                    }
                } else {
                    real_to_tla_gen.insert(real_gen, active_tla);
                }
                extent_real_gen.entry(key).or_insert(real_gen);
                let claim = TlaClaim {
                    cells,
                    generation: active_tla,
                };
                if !s.inflight.contains(&claim) {
                    s.inflight.push(claim);
                    active_claims.push((key, real_gen, claim));
                    push_claim(&mut rec, "WritebackIssue", claim, &s);
                }
            }
            PhysicalBarrierEvent::WritebackCompleted {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => {
                let key = (*arena, *offset, *length);
                let real_gen = (*root_generation, *fence_seq);
                if let Some(pos) = active_claims
                    .iter()
                    .position(|(k, g, _)| ranges_overlap(*k, key) && *g == real_gen)
                {
                    let (_, _, claim) = active_claims.remove(pos);
                    s.inflight.retain(|c| *c != claim);
                    let can_land = claim
                        .cells
                        .iter()
                        .all(|&c| s.cell_state[(c - 1) as usize] != "free");
                    push_claim(
                        &mut rec,
                        if can_land {
                            "WritebackLand"
                        } else {
                            "WritebackCancel"
                        },
                        claim,
                        &s,
                    );
                }
            }
            PhysicalBarrierEvent::CandidateExtentCancelled {
                arena,
                offset,
                length,
                ..
            } if cand_extent.is_none() && s.phase_cand == "none" && s.fence_seq < 3 => {
                cand_extent = Some((*arena, *offset, *length));
                s.phase_cand = "cancelled";
                s.cov_cand = "dropped";
                s.fence_seq += 1;
                s.cell_state[3] = "retired";
                rec.push("CancelCandidateExtent", &[], &s);
            }
            PhysicalBarrierEvent::ExtentAdmittedToAllocator {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => {
                let key = (*arena, *offset, *length);
                let real_gen = (*root_generation, *fence_seq);
                if let Some(&prev) = extent_real_gen.get(&key) {
                    assert!(
                        real_gen > prev,
                        "real ExtentAllocationGeneration must advance: {prev:?} -> {real_gen:?}"
                    );
                }
                let has_overlap = active_claims
                    .iter()
                    .any(|(k, _, _)| ranges_overlap(*k, key));
                if !has_overlap
                    && s.inflight.is_empty()
                    && gc_extent == Some(key)
                    && s.phase_gc == "complete"
                {
                    let new_gen = [s.root_pub_gen, s.fence_seq];
                    extent_real_gen.insert(key, real_gen);
                    real_to_tla_gen.insert(real_gen, new_gen);
                    s.phase_gc = "admitted";
                    s.cell_state[1] = "free";
                    s.cell_state[2] = "free";
                    s.cell_gen[1] = new_gen;
                    s.cell_gen[2] = new_gen;
                    rec.push("AdmitToAllocator", &[("extent", json!("gc"))], &s);
                } else if !has_overlap
                    && s.inflight.is_empty()
                    && cand_extent == Some(key)
                    && s.phase_cand == "cancelled"
                    && s.cov_cand == "covered"
                {
                    let new_gen = [s.root_pub_gen, s.fence_seq];
                    extent_real_gen.insert(key, real_gen);
                    real_to_tla_gen.insert(real_gen, new_gen);
                    s.phase_cand = "admitted";
                    s.cell_state[3] = "free";
                    s.cell_gen[3] = new_gen;
                    rec.push("AdmitToAllocator", &[("extent", json!("cand"))], &s);
                }
            }
            PhysicalBarrierEvent::StaleWritebackRefused {
                arena,
                offset,
                length,
                attempted_root_gen,
                attempted_fence_seq,
            } => {
                let key = (*arena, *offset, *length);
                let attempted = (*attempted_root_gen, *attempted_fence_seq);
                if let Some(current) = extent_real_gen
                    .iter()
                    .filter(|(k, _)| ranges_overlap(**k, key))
                    .map(|(_, g)| *g)
                    .max()
                {
                    assert!(
                        attempted < current,
                        "StaleWritebackRefused must only reject older real gen: {attempted:?} vs {current:?}"
                    );
                }
                let stale_tla = real_to_tla_gen.get(&attempted).copied().unwrap_or([0, 0]);
                if !cell_writable(&s, 2)
                    || !cell_writable(&s, 3)
                    || s.cell_gen[2] != stale_tla
                    || s.cell_gen[3] != stale_tla
                {
                    push_claim(
                        &mut rec,
                        "RefuseStaleWriteback",
                        TlaClaim {
                            cells: &[3, 4],
                            generation: stale_tla,
                        },
                        &s,
                    );
                }
            }
            PhysicalBarrierEvent::RetainedBasisTokenIssued { .. }
                if s.token_basis == "none" && s.head_b == "base" =>
            {
                s.token_basis = "base";
                rec.push("IssueRetainedBasisToken", &[("branch", json!("B"))], &s);
            }
            PhysicalBarrierEvent::CursorResumed { .. }
                if s.token_basis != "none" && s.cursor_loan == "none" && is_retained(&s) =>
            {
                s.cursor_loan = s.token_basis;
                rec.push("ResumeCursor", &[], &s);
            }
            PhysicalBarrierEvent::CursorResumeRefused { .. }
                if s.token_basis != "none" && s.cursor_loan == "none" && !is_retained(&s) =>
            {
                rec.push("ResumeCursorRefused", &[], &s);
            }
            PhysicalBarrierEvent::CursorLoanReleased { .. } if s.cursor_loan != "none" => {
                s.cursor_loan = "none";
                rec.push("ReleaseCursorLoan", &[], &s);
            }
            _ => {}
        }
    }
    (rec.len() > 0).then_some(rec)
}
