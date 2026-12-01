//! Store's independent rewalk of one collapsed WAL-first run: the two roots
//! on media it joins, every member tied to its own uniquely sampled C.9
//! member and WAL frame, and the Physics run predicate over both actual
//! inventories. The run's intermediate roots were never written, so none is
//! read.

use worth_store_physical_backend::AdmittedRecoveryFilesystemMedia;
use worth_store_physical_format::{PhysicalInventoryTranscriptV1, PhysicalRecordFormatDeclaration};
use worth_store_recovery_physics::{
    ObservedOrdinaryRootMember, ReleasedInventoryView, VerifiedOrdinaryRootRun,
};

use super::super::super::{
    completed_history::{
        native_storage::HistoricalWalkStorage, CompletedHistoryHeadFold, CompletedHistoryHeadStep,
    },
    control_frames::{FundedCompletedHistoricalRawSlices, SelectedControlMediaFingerprint},
    resident::{decode_storage::RejoinDecoded, StoreRejoinResidentLedger},
    SelectedMediaRejoinDenial as Denial, MAX_DISCOVERY_BYTES, MAX_DISCOVERY_ENTRIES,
};
use super::super::{
    addressed_root, delta,
    ordinary_member::{self, MatchedOrdinaryMember, MemberStamp},
};
use super::{DISCOVERY_HEADROOM, OPERATION_ROSTER_WIDTH};
use crate::physical_runtime::{
    IntegrityAdmittedRecoveryWalFrame, PhysicalRecoveryReadAllocation,
    StoreRecoveryBindingFreshnessSample,
};

/// What each member holds beside its decoded projection while the run is
/// rewalked: its roster entry, its match and its observed view.
const MEMBER_WIDTH: u64 = OPERATION_ROSTER_WIDTH
    + std::mem::size_of::<MatchedOrdinaryMember>() as u64
    + std::mem::size_of::<ObservedOrdinaryRootMember<'static>>() as u64;

#[allow(clippy::too_many_arguments)]
pub(in crate::physical_runtime::recovery_construction::selected_rejoin) fn verify_ordinary_run(
    media: AdmittedRecoveryFilesystemMedia,
    run: &VerifiedOrdinaryRootRun,
    topology: PhysicalInventoryTranscriptV1,
    sample: &StoreRecoveryBindingFreshnessSample,
    selected_wal: &[IntegrityAdmittedRecoveryWalFrame],
    cutoff: u64,
    format: PhysicalRecordFormatDeclaration,
    node_capacity: u16,
    retained_peak_bytes: u64,
) -> Result<
    (
        AdmittedRecoveryFilesystemMedia,
        SelectedControlMediaFingerprint,
    ),
    Denial,
> {
    let members = run.members();
    if run.source_topology() != topology {
        return Err(Denial::WalFate);
    }
    let held = (members.len() as u64)
        .checked_mul(MEMBER_WIDTH)
        .and_then(|members| members.checked_add(DISCOVERY_HEADROOM))
        .and_then(|fixed| fixed.checked_add(retained_peak_bytes))
        .filter(|_| members.len() as u64 <= MAX_DISCOVERY_ENTRIES)
        .ok_or(Denial::BoundExceeded)?;
    let budget = delta::MAX_TRANSITION_MEMORY
        .checked_sub(held)
        .ok_or(Denial::BoundExceeded)?;
    let mut matched = Vec::new();
    matched
        .try_reserve_exact(members.len())
        .map_err(|_| Denial::BoundExceeded)?;
    let mut decoded = 0_u64;
    for member in members {
        let left = budget.checked_sub(decoded).ok_or(Denial::BoundExceeded)?;
        let member = ordinary_member::match_step(
            MemberStamp::of_run(*member),
            sample,
            selected_wal,
            cutoff,
            left,
            format,
        )?;
        decoded = decoded
            .checked_add(member.retained_scratch_bytes())
            .ok_or(Denial::BoundExceeded)?;
        matched.push(member);
    }
    let left = budget.checked_sub(decoded).ok_or(Denial::BoundExceeded)?;
    let mut remaining = left;
    let mut discovery = media
        .bounded_discovery(MAX_DISCOVERY_ENTRIES, MAX_DISCOVERY_BYTES)
        .map_err(Denial::Qualification)?;
    let source = addressed_root::observe(
        &mut discovery,
        run.source_generation(),
        node_capacity,
        format,
        run.source_topology(),
        None,
    )?;
    let result = addressed_root::observe(
        &mut discovery,
        run.result_generation(),
        node_capacity,
        format,
        run.result_topology(),
        None,
    )?;
    let source_snapshot = delta::snapshot(
        &mut discovery,
        &source.root,
        &source.free,
        format,
        &mut remaining,
    )?;
    let result_snapshot = delta::snapshot(
        &mut discovery,
        &result.root,
        &result.free,
        format,
        &mut remaining,
    )?;
    if source_snapshot.transcript != run.source_topology()
        || result_snapshot.transcript != run.result_topology()
    {
        return Err(Denial::RoutingFrame);
    }
    let observed = matched
        .iter()
        .map(MatchedOrdinaryMember::observed)
        .collect::<Vec<_>>();
    run.recheck_actual_media(
        ReleasedInventoryView::new(
            &source.root,
            &source.free,
            &source_snapshot.routes,
            &source_snapshot.segments,
            &source_snapshot.free_entries,
        ),
        ReleasedInventoryView::new(
            &result.root,
            &result.free,
            &result_snapshot.routes,
            &result_snapshot.segments,
            &result_snapshot.free_entries,
        ),
        &observed,
        format,
        delta::MAX_TRANSITION_ENTRIES,
        remaining,
    )
    .map_err(|denial| delta::replay_denial(denial.exceeded_bound()))?;
    let mut fingerprint = SelectedControlMediaFingerprint::observed(Vec::new());
    fingerprint.try_extend_bounded(source_snapshot.fingerprint, left)?;
    fingerprint.try_extend_bounded(result_snapshot.fingerprint, left)?;
    Ok((discovery.finish(), fingerprint))
}

/// One completed collapsed run: funded Store reads, the Physics run
/// predicate, and an unchanged-head step in the Store fold.
#[allow(clippy::too_many_arguments)]
pub(in crate::physical_runtime::recovery_construction::selected_rejoin) fn verify_completed_ordinary_run(
    media: AdmittedRecoveryFilesystemMedia,
    window: &mut PhysicalRecoveryReadAllocation<'_>,
    resident: &mut StoreRejoinResidentLedger,
    raw: &mut FundedCompletedHistoricalRawSlices,
    fold: &mut CompletedHistoryHeadFold,
    run: &VerifiedOrdinaryRootRun,
    topology: PhysicalInventoryTranscriptV1,
    sample: &StoreRecoveryBindingFreshnessSample,
    frames: &[IntegrityAdmittedRecoveryWalFrame],
    cutoff: u64,
    format: PhysicalRecordFormatDeclaration,
    node_capacity: u16,
) -> Result<
    (
        AdmittedRecoveryFilesystemMedia,
        SelectedControlMediaFingerprint,
    ),
    Denial,
> {
    if run.source_topology() != topology {
        return Err(Denial::WalFate);
    }
    let mut decoded: Vec<RejoinDecoded<MatchedOrdinaryMember>> =
        HistoricalWalkStorage::new(window, resident, raw).reserve_vec(run.members().len())?;
    let mut matched = Ok(());
    for member in run.members() {
        match ordinary_member::match_step_with_storage(
            MemberStamp::of_run(*member),
            sample,
            frames,
            cutoff,
            format,
            window,
            resident,
        ) {
            Ok(member) => decoded.push(member),
            Err(denial) => {
                matched = Err(denial);
                break;
            }
        }
    }
    let rewalked = matched.and_then(|()| {
        rewalk_completed(
            media,
            window,
            resident,
            raw,
            fold,
            run,
            &decoded,
            format,
            node_capacity,
        )
    });
    // Every decoded member is released, whether or not the run held.
    for member in decoded.drain(..) {
        member.release(resident);
    }
    HistoricalWalkStorage::new(window, resident, raw).discard_vec(decoded)?;
    rewalked
}

#[allow(clippy::too_many_arguments)]
fn rewalk_completed(
    media: AdmittedRecoveryFilesystemMedia,
    window: &mut PhysicalRecoveryReadAllocation<'_>,
    resident: &mut StoreRejoinResidentLedger,
    raw: &mut FundedCompletedHistoricalRawSlices,
    fold: &mut CompletedHistoryHeadFold,
    run: &VerifiedOrdinaryRootRun,
    members: &[RejoinDecoded<MatchedOrdinaryMember>],
    format: PhysicalRecordFormatDeclaration,
    node_capacity: u16,
) -> Result<
    (
        AdmittedRecoveryFilesystemMedia,
        SelectedControlMediaFingerprint,
    ),
    Denial,
> {
    let mut discovery = media
        .bounded_discovery(MAX_DISCOVERY_ENTRIES, MAX_DISCOVERY_BYTES)
        .map_err(Denial::Qualification)?;
    let mut storage = HistoricalWalkStorage::new(window, resident, raw);
    let source = addressed_root::observe_with_storage(
        &mut discovery,
        run.source_generation(),
        node_capacity,
        format,
        run.source_topology(),
        None,
        &mut storage,
    )?;
    let result = addressed_root::observe_with_storage(
        &mut discovery,
        run.result_generation(),
        node_capacity,
        format,
        run.result_topology(),
        None,
        &mut storage,
    )?;
    let source_snapshot = delta::snapshot_with_storage(
        &mut discovery,
        &source.root,
        &source.free,
        format,
        &mut storage,
    )?;
    let result_snapshot = delta::snapshot_with_storage(
        &mut discovery,
        &result.root,
        &result.free,
        format,
        &mut storage,
    )?;
    if source_snapshot.transcript != run.source_topology()
        || result_snapshot.transcript != run.result_topology()
    {
        return Err(Denial::RoutingFrame);
    }
    let source_view = ReleasedInventoryView::new(
        &source.root,
        &source.free,
        &source_snapshot.routes,
        &source_snapshot.segments,
        &source_snapshot.free_entries,
    );
    let result_view = ReleasedInventoryView::new(
        &result.root,
        &result.free,
        &result_snapshot.routes,
        &result_snapshot.segments,
        &result_snapshot.free_entries,
    );
    let mut observed: Vec<ObservedOrdinaryRootMember<'_>> = storage.reserve_vec(members.len())?;
    for member in members {
        observed.push(member.data().observed());
    }
    let projections = storage.reserve_vec(observed.len());
    let mut projections = match projections {
        Ok(projections) => projections,
        Err(denial) => {
            let _ = storage.discard_vec(observed);
            return Err(denial);
        }
    };
    for member in &observed {
        projections.push(member.projection);
    }
    let base_required = VerifiedOrdinaryRootRun::maximum_recheck_heap_bytes(
        source_view,
        result_view,
        &projections,
        delta::MAX_TRANSITION_ENTRIES,
    );
    if let Err(denial) = storage.discard_vec(projections) {
        let _ = storage.discard_vec(observed);
        return Err(denial);
    }
    let required = (members.len() as u64)
        .checked_mul(MEMBER_WIDTH)
        .and_then(|width| base_required.and_then(|required| required.checked_add(width)));
    let Some(required) = required else {
        let _ = storage.discard_vec(observed);
        return Err(Denial::BoundExceeded);
    };
    if let Err(denial) = storage
        .resident
        .transient(required)
        .map_err(Denial::Resident)
    {
        let _ = storage.discard_vec(observed);
        return Err(denial);
    }
    let grant = match window.reserve_owned(required).map_err(Denial::Resident) {
        Ok(grant) => grant,
        Err(denial) => {
            let _ = HistoricalWalkStorage::new(window, resident, raw).discard_vec(observed);
            return Err(denial);
        }
    };
    if let Err(denial) = resident.retain(required).map_err(Denial::Resident) {
        drop(grant);
        let _ = HistoricalWalkStorage::new(window, resident, raw).discard_vec(observed);
        return Err(denial);
    }
    let rechecked = run.recheck_actual_media(
        source_view,
        result_view,
        &observed,
        format,
        delta::MAX_TRANSITION_ENTRIES,
        required,
    );
    drop(grant);
    resident.release(required);
    let mut storage = HistoricalWalkStorage::new(window, resident, raw);
    storage.discard_vec(observed)?;
    rechecked.map_err(|denial| delta::replay_denial(denial.exceeded_bound()))?;
    fold.apply(CompletedHistoryHeadStep::Ordinary {
        source: &source.root,
        result: &result.root,
    })?;
    let mut fingerprint = source.fingerprint;
    fingerprint.extend_with_storage(result.fingerprint, &mut storage)?;
    fingerprint.extend_with_storage(source_snapshot.fingerprint, &mut storage)?;
    fingerprint.extend_with_storage(result_snapshot.fingerprint, &mut storage)?;
    storage.discard_vec(source_snapshot.routes)?;
    storage.discard_vec(source_snapshot.segments)?;
    storage.discard_vec(source_snapshot.free_entries)?;
    storage.discard_vec(result_snapshot.routes)?;
    storage.discard_vec(result_snapshot.segments)?;
    storage.discard_vec(result_snapshot.free_entries)?;
    Ok((discovery.finish(), fingerprint))
}
