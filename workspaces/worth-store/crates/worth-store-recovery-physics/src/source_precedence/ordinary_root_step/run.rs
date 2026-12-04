//! One checked edge across a collapsed WAL-first chain. Checkpoint publishes
//! only the last root of a committed chain, so the roots its intermediate
//! ordinary members produced never reach media. The run joins the two roots
//! that did, the source and the result, through every member in WAL order:
//! each member is folded over the inventory and root the previous one left,
//! by exactly the predicate a single root step is checked with. The caller
//! must still independently read both rooted inventories from media.

use super::*;

/// The exact C.9 member identity one member of a run binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedOrdinaryRunMember {
    pub(super) operation: [u8; 32],
    pub(super) group: PhysicalRedoGroupBinding,
    pub(super) fate: RecoveryOperationFate,
    pub(super) redo_sha256: [u8; 32],
    pub(super) lsn_range: WalLsnRange,
}

impl VerifiedOrdinaryRunMember {
    pub const fn operation(self) -> [u8; 32] {
        self.operation
    }
    pub const fn group(self) -> PhysicalRedoGroupBinding {
        self.group
    }
    pub const fn fate(self) -> RecoveryOperationFate {
        self.fate
    }
    pub const fn redo_sha256(self) -> [u8; 32] {
        self.redo_sha256
    }
    pub const fn lsn_range(self) -> WalLsnRange {
        self.lsn_range
    }

    fn of_admitted(member: &AdmittedRootStepMemberView<'_>) -> Self {
        Self {
            operation: member.operation(),
            group: member.group(),
            fate: member.fate(),
            redo_sha256: member.canonical_redo_sha256(),
            lsn_range: member.lsn_range(),
        }
    }

    fn of_observed(member: &ObservedOrdinaryRootMember<'_>) -> Self {
        Self {
            operation: member.operation,
            group: member.group,
            fate: member.fate,
            redo_sha256: member.canonical_redo_sha256,
            lsn_range: member.lsn_range,
        }
    }
}

/// A checked edge across at least two ordinary members whose intermediate
/// roots never reached media. Not a Blob lifecycle certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedOrdinaryRootRun {
    source: PhysicalInventoryTranscriptV1,
    result: PhysicalInventoryTranscriptV1,
    source_generation: u64,
    members: Box<[VerifiedOrdinaryRunMember]>,
    scratch_bytes: u64,
}

impl VerifiedOrdinaryRootRun {
    /// Additional peak the actual-media recheck uses beside its borrowed
    /// inventories and decoded projections, so Store can admit it first.
    pub fn maximum_recheck_heap_bytes(
        source: ReleasedInventoryView<'_>,
        result: ReleasedInventoryView<'_>,
        projections: &[&PersistedPhysicalRecoveryProjection],
        maximum_entries: u64,
    ) -> Option<u64> {
        run_charge(
            source,
            result,
            projections.iter().copied(),
            projections.len(),
            maximum_entries,
        )
        .ok()
    }

    /// Early C.9 member views, in WAL order, let PageAdmission prove a root
    /// chain across a collapsed run before the redo plan exists.
    pub fn admit_preplanning(
        source: ReleasedInventoryView<'_>,
        result: ReleasedInventoryView<'_>,
        members: &[AdmittedRootStepMemberView<'_>],
        format: PhysicalRecordFormatDeclaration,
        maximum_entries: u64,
        maximum_scratch_bytes: u64,
    ) -> Result<Self, OrdinaryRootStepDenial> {
        Self::check(
            source,
            result,
            members.iter().map(|member| {
                (
                    VerifiedOrdinaryRunMember::of_admitted(member),
                    member.materialization(),
                )
            }),
            members.len(),
            format,
            maximum_entries,
            maximum_scratch_bytes,
        )
    }

    /// Store forms `observed` from the exact, uniquely sampled durable WAL
    /// members and supplies separately rewalked source and result
    /// inventories; the run is checked again over them.
    pub fn recheck_actual_media(
        &self,
        source: ReleasedInventoryView<'_>,
        result: ReleasedInventoryView<'_>,
        observed: &[ObservedOrdinaryRootMember<'_>],
        format: PhysicalRecordFormatDeclaration,
        maximum_entries: u64,
        maximum_scratch_bytes: u64,
    ) -> Result<u64, OrdinaryRootStepDenial> {
        if observed.len() != self.members.len()
            || observed
                .iter()
                .zip(self.members.iter())
                .any(|(observed, member)| {
                    VerifiedOrdinaryRunMember::of_observed(observed) != *member
                })
        {
            return Err(OrdinaryRootStepDenial::InvalidMember);
        }
        let checked = Self::check(
            source,
            result,
            observed.iter().map(|member| {
                (
                    VerifiedOrdinaryRunMember::of_observed(member),
                    member.projection,
                )
            }),
            observed.len(),
            format,
            maximum_entries,
            maximum_scratch_bytes,
        )?;
        if checked.source != self.source || checked.result != self.result {
            return Err(OrdinaryRootStepDenial::InvalidDelta);
        }
        Ok(checked.scratch_bytes)
    }

    pub(super) fn check<'p>(
        source: ReleasedInventoryView<'_>,
        result: ReleasedInventoryView<'_>,
        members: impl Iterator<
                Item = (
                    VerifiedOrdinaryRunMember,
                    &'p PersistedPhysicalRecoveryProjection,
                ),
            > + Clone,
        count: usize,
        format: PhysicalRecordFormatDeclaration,
        maximum_entries: u64,
        maximum_scratch_bytes: u64,
    ) -> Result<Self, OrdinaryRootStepDenial> {
        use OrdinaryRootStepDenial as Denial;
        let projections = members.clone().map(|(_, projection)| projection);
        let charge = run_charge(source, result, projections.clone(), count, maximum_entries)?;
        let scratch_bytes = RootHistoryAllowance::scratch_bytes(maximum_scratch_bytes)
            .admit(charge)
            .map_err(Denial::BoundExceeded)?;
        let result_generation = u64::try_from(count)
            .ok()
            .and_then(|count| source.root.generation().checked_add(count));
        if count < 2
            || result_generation != Some(result.root.generation())
            || result.root.generation() != result.free.generation()
        {
            return Err(Denial::InvalidMember);
        }
        let mut operations = Vec::with_capacity(count);
        let mut previous: Option<VerifiedOrdinaryRunMember> = None;
        for (index, (member, projection)) in members.clone().enumerate() {
            let source_generation = source.root.generation().checked_add(index as u64);
            if matches!(member.fate, RecoveryOperationFate::ProvenNoEffect)
                || matches!(
                    projection.operation(),
                    Semantic::RecordsDropped { .. } | Semantic::TerminalReleaseHeadRetired(_)
                )
                || Some(projection.source_root_generation()) != source_generation
                || previous.is_some_and(|previous| {
                    member.lsn_range.start().get() < previous.lsn_range.end_exclusive().get()
                })
            {
                return Err(Denial::InvalidMember);
            }
            operations.push(member.operation);
            previous = Some(member);
        }
        operations.sort_unstable();
        if operations.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Denial::InvalidMember);
        }
        drop(operations);
        let source_topology =
            transcript(source, format, maximum_entries).map_err(|_| Denial::InvalidSource)?;
        let result_topology =
            transcript(result, format, maximum_entries).map_err(|_| Denial::InvalidResult)?;
        if !fold_members(source, result, projections, maximum_entries)? {
            return Err(Denial::InvalidDelta);
        }
        Ok(Self {
            source: source_topology,
            result: result_topology,
            source_generation: source.root.generation(),
            members: members.map(|(member, _)| member).collect(),
            scratch_bytes,
        })
    }

    pub const fn source_topology(&self) -> PhysicalInventoryTranscriptV1 {
        self.source
    }
    pub const fn result_topology(&self) -> PhysicalInventoryTranscriptV1 {
        self.result
    }
    pub const fn source_generation(&self) -> u64 {
        self.source_generation
    }
    /// The first generation on media above the source: one per member.
    pub fn result_generation(&self) -> u64 {
        self.source_generation + self.members.len() as u64
    }
    pub fn members(&self) -> &[VerifiedOrdinaryRunMember] {
        &self.members
    }
    /// The WAL end of the last member; every member precedes it.
    pub fn lsn_end(&self) -> WalLsnRange {
        self.members[self.members.len() - 1].lsn_range
    }
    pub const fn scratch_bytes(&self) -> u64 {
        self.scratch_bytes
    }
    /// The member roster this edge retains beside its two transcripts.
    pub fn owned_heap_bytes(&self) -> Option<u64> {
        u64::try_from(self.members.len())
            .ok()?
            .checked_mul(std::mem::size_of::<VerifiedOrdinaryRunMember>() as u64)
    }
}

/// The single-step charge over every member, plus the member roster the run
/// keeps and the operation identities sorted to verify uniqueness.
/// No allocation precedes it.
fn run_charge<'p>(
    source: ReleasedInventoryView<'_>,
    result: ReleasedInventoryView<'_>,
    projections: impl Iterator<Item = &'p PersistedPhysicalRecoveryProjection> + Clone,
    count: usize,
    limit: u64,
) -> Result<u64, OrdinaryRootStepDenial> {
    let roster = u64::try_from(count)
        .ok()
        .and_then(|count| {
            count.checked_mul(
                (std::mem::size_of::<VerifiedOrdinaryRunMember>() + std::mem::size_of::<[u8; 32]>())
                    as u64,
            )
        })
        .ok_or(OrdinaryRootStepDenial::SizeOverflow)?;
    scratch_charge(source, result, projections, limit)?
        .checked_add(roster)
        .ok_or(OrdinaryRootStepDenial::SizeOverflow)
}
