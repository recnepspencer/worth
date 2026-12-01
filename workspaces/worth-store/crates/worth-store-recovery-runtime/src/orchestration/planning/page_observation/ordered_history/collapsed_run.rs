//! A collapsed WAL-first chain in the checkpoint-to-selected walk. Checkpoint
//! publishes only the last root of a committed chain, so the roots its
//! intermediate members produced were never written. From the first member
//! whose result root is absent, the walk takes each next member, charges its
//! step and looks for its result root, until a root is on media or the
//! selected root is reached. Physics then checks the whole run between the
//! two roots that are on media.

use worth_store::physical_runtime::BoundedRecoveryFilesystemDiscovery;
use worth_store_physical_format::PhysicalRecordFormatDeclaration;
use worth_store_recovery_physics::{
    decide_ordered_root_step_basis, AdmittedPhysicalRedoMembers, AdmittedRootStepMemberView,
    OrderedRootStepBasis, RetirementReleaseIntent,
};

use crate::integrity_ingress::RecoveryIntegrityIngressTrace;
use crate::orchestration::planning::manifest_entry_budget::ManifestEntryBudget;
use crate::orchestration::recovery_budget::RecoveryAllowance;

use super::step_roots::{self, Observed, Reread, Stepped};
use super::{charge, Verdict, WalkFailure};

/// The members of one collapsed run, in WAL order, and the first root above
/// them on media: `None` where that is the selected root.
pub(super) type CollapsedRun<'r> = (Vec<AdmittedRootStepMemberView<'r>>, Option<Reread>);

/// What the walk holds while it extends one collapsed run.
pub(super) struct RunWalk<'w, 'r> {
    pub(super) discovery: &'w mut BoundedRecoveryFilesystemDiscovery,
    pub(super) budget: &'w mut ManifestEntryBudget,
    pub(super) trace: &'w mut RecoveryIntegrityIngressTrace,
    pub(super) format: PhysicalRecordFormatDeclaration,
    pub(super) redo: &'r AdmittedPhysicalRedoMembers,
    pub(super) release_intents: &'w [RetirementReleaseIntent],
    pub(super) cutoff: u64,
    pub(super) staging: RecoveryAllowance,
    pub(super) held_before_run: u64,
}

impl<'r> RunWalk<'_, 'r> {
    /// Extends the run `first` began over `source`, whose result root is
    /// not on media. Every later root of the run must be a WAL member's: a
    /// retirement or released root is always published on its own.
    pub(super) fn extend(
        self,
        first: AdmittedRootStepMemberView<'r>,
        source: Observed<'_>,
        selected: Observed<'_>,
    ) -> Result<CollapsedRun<'r>, WalkFailure> {
        let Self {
            discovery,
            budget,
            trace,
            format,
            redo,
            release_intents,
            cutoff,
            staging,
            held_before_run,
        } = self;
        let mut members = Vec::new();
        push_member(&mut members, first, staging, held_before_run)?;
        loop {
            let generation = source
                .root
                .generation()
                .checked_add(members.len() as u64)
                .proven()?;
            let mut matching = redo
                .admitted_root_step_members()
                .filter(|member| member.materialization().source_root_generation() == generation);
            let member = matching.next();
            if matching.next().is_some() {
                return Err(WalkFailure::Unverified);
            }
            // `first` is already a WAL member, so every intermediate step of
            // the run lies strictly past any retirement prefix.
            let basis = decide_ordered_root_step_basis(
                generation,
                false,
                cutoff,
                member.is_some(),
                release_intents,
            )
            .proven()?;
            let (OrderedRootStepBasis::WalMember, Some(member)) = (basis, member) else {
                return Err(WalkFailure::Unverified);
            };
            let stepped = step_roots::charge_and_reread(
                discovery,
                budget,
                trace,
                format,
                charge::step(Some(&member)).proven()?,
                generation.checked_add(1).proven()?,
                source,
                selected,
            )?;
            push_member(&mut members, member, staging, held_before_run)?;
            match stepped {
                Stepped::Selected => return Ok((members, None)),
                Stepped::Reread(reread) => return Ok((members, Some(reread))),
                Stepped::Collapsed => {}
            }
        }
    }
}

/// Charges the prospective `members` buffer against `staging` before reserving
/// host memory, mapping both bound and host allocation refusals to recovery
/// limits rather than verification failure.
fn push_member<'r>(
    members: &mut Vec<AdmittedRootStepMemberView<'r>>,
    member: AdmittedRootStepMemberView<'r>,
    staging: RecoveryAllowance,
    held_before_run: u64,
) -> Result<(), WalkFailure> {
    let next_len = members
        .len()
        .checked_add(1)
        .ok_or(WalkFailure::CountOverflow)?;
    if next_len > members.capacity() {
        let elem_bytes = std::mem::size_of::<AdmittedRootStepMemberView<'_>>() as u64;
        let left = WalkFailure::left(staging, held_before_run)?;
        let desired = members.capacity().saturating_mul(2).max(next_len).max(4);
        let cap_limit = usize::try_from(left / elem_bytes).unwrap_or(usize::MAX);
        let target = desired.min(cap_limit).max(next_len);
        let requested = (target as u64)
            .checked_mul(elem_bytes)
            .ok_or(WalkFailure::CountOverflow)?;
        let total = held_before_run
            .checked_add(requested)
            .ok_or(WalkFailure::CountOverflow)?;
        WalkFailure::hold(staging, total)?;
        let additional = target - members.len();
        members
            .try_reserve_exact(additional)
            .map_err(|_| WalkFailure::past_scratch(requested, left, staging))?;
        let actual = (members.capacity() as u64)
            .checked_mul(elem_bytes)
            .ok_or(WalkFailure::CountOverflow)?;
        let total = held_before_run
            .checked_add(actual)
            .ok_or(WalkFailure::CountOverflow)?;
        WalkFailure::hold(staging, total)?;
    }
    members.push(member);
    Ok(())
}
