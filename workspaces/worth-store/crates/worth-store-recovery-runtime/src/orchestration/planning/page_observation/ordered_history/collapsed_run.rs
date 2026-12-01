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
    pub(super) retirement_prefix: bool,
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
            retirement_prefix,
        } = self;
        let mut members = vec![first];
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
            let basis = decide_ordered_root_step_basis(
                generation,
                retirement_prefix,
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
            members.try_reserve(1).proven()?;
            members.push(member);
            match stepped {
                Stepped::Selected => return Ok((members, None)),
                Stepped::Reread(reread) => return Ok((members, Some(reread))),
                Stepped::Collapsed => {}
            }
        }
    }
}
