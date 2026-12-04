use std::sync::Arc;

use im::OrdMap;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::mvcc::CompanionBranchImage;
use worth_relational::facade::publication::PatchStreamPosition;
use worth_relational::facade::runtime::PositionedRelationalSnapshot;

use super::super::RecordedSettlementIdentity;

use super::mark_state::MarkState;
use super::mark_state::{SettlementCurrentness, SettlementMarks};
use worth_query_execution_contracts::facade::FullVerificationReason;

pub enum EqualOutputCurrentness {
    NoConsequence,
    CanonicallyEqualClean(Arc<RecordedSettlementIdentity>),
    Pending,
    FullVerificationRequired,
}

/// No history is nested inside a MarkState. Historical clearing therefore
/// retains the earlier state without building recursive history ownership.
#[derive(Clone, Debug)]
pub struct BranchMarkRoot {
    /// Shared only by replacements that retain this exact history map.

    /// What the oldest retained version shares with versions that have left.
    pub current: Arc<MarkState>,
    pub last_native_marking: Option<super::logical_marking::NativeMarkingReport>,
    pub past: OrdMap<Option<PatchStreamPosition>, HistoricalMarkState>,
}

#[derive(Clone, Debug)]
pub struct HistoricalMarkState {
    pub root_id: u64,
    pub commit_id: Option<CommitId>,
    pub state: Arc<MarkState>,
    pub next_delivery: Arc<RetainedTouchDelivery>,
}

#[derive(Debug)]
pub struct RetainedTouchDelivery {
    pub keys: Option<Arc<[super::fact_key::FactPostingKey]>>,
}

/// Whether a row's read basis must still be in the retained history.
#[derive(Clone, Copy, Eq, PartialEq)]
enum ReadBasis {
    Retained,
    /// The row is the origin of an authentic equality chain. Its output was
    /// proved equal to its successor while its basis was retained, so a basis
    /// that has since left the window leaves the chain's terminal to decide.
    Superseded,
}

/// Only exact native source selection can construct this observation.
pub struct SnapshotAlignedMarkState<'selected> {
    state: Arc<MarkState>,
    retained: Arc<BranchMarkRoot>,
    current_root_id: u64,
    current_commit_id: Option<CommitId>,
    current_position: Option<PatchStreamPosition>,
    observed_position: Option<PatchStreamPosition>,
    selected: &'selected PositionedRelationalSnapshot,
}

impl BranchMarkRoot {
    pub fn initial() -> Self {
        Self {
            current: Arc::new(MarkState::initial()),
            last_native_marking: None,
            past: OrdMap::new(),
        }
    }
}

impl<'selected> SnapshotAlignedMarkState<'selected> {
    pub fn recovery_state(&self) -> Arc<MarkState> {
        Arc::clone(&self.state)
    }
    pub fn into_full_verification_state(self) -> Arc<MarkState> {
        self.state
    }

    /// The caller resolves its source snapshot before reading the companion.
    /// Sparse positions from other branches are irrelevant: selection is exact,
    /// never a floor lookup or an assumption of consecutive global positions.
    pub fn select_image(
        image: CompanionBranchImage<BranchMarkRoot>,
        selected: &'selected PositionedRelationalSnapshot,
    ) -> Result<Self, FullVerificationReason> {
        Self::observe_image(&image, selected)
    }

    pub fn observe_image(
        image: &CompanionBranchImage<BranchMarkRoot>,
        selected: &'selected PositionedRelationalSnapshot,
    ) -> Result<Self, FullVerificationReason> {
        if image.position() == selected.position()
            && image.root_id() == selected.root_id()
            && image.commit_id() == selected.commit_id()
        {
            return Ok(Self {
                state: Arc::clone(&image.payload().current),
                retained: Arc::clone(image.payload()),
                current_root_id: image.root_id(),
                current_commit_id: image.commit_id(),
                current_position: image.position(),
                observed_position: selected.position(),
                selected,
            });
        }
        let historical = image
            .payload()
            .past
            .get(&selected.position())
            .filter(|row| {
                row.root_id == selected.root_id() && row.commit_id == selected.commit_id()
            })
            .ok_or(FullVerificationReason::RetainedDeliveryGap)?;
        Ok(Self {
            state: Arc::clone(&historical.state),
            retained: Arc::clone(image.payload()),
            current_root_id: image.root_id(),
            current_commit_id: image.commit_id(),
            current_position: image.position(),
            observed_position: selected.position(),
            selected,
        })
    }

    /// Registration edits the live image of the already-selected branch,
    /// including when its own read basis is retained. Consume equality at
    /// that live image; replay separately governs the registrant's facts.
    pub fn observe_registration_image(
        image: &CompanionBranchImage<BranchMarkRoot>,
        selected: &'selected PositionedRelationalSnapshot,
    ) -> Self {
        Self {
            state: Arc::clone(&image.payload().current),
            retained: Arc::clone(image.payload()),
            current_root_id: image.root_id(),
            current_commit_id: image.commit_id(),
            current_position: image.position(),
            observed_position: image.position(),
            selected,
        }
    }

    pub fn currentness(
        &self,
        settlement: &RecordedSettlementIdentity,
    ) -> SettlementCurrentness<'_> {
        self.row_currentness(settlement, ReadBasis::Retained)
    }

    fn row_currentness(
        &self,
        settlement: &RecordedSettlementIdentity,
        read_basis: ReadBasis,
    ) -> SettlementCurrentness<'_> {
        let row = match self.admit_row(settlement, read_basis) {
            Ok(row) => row,
            Err(currentness) => return currentness,
        };
        if let Some(reason) = row.verification_requirement {
            return SettlementCurrentness::FullVerificationRequired(reason);
        }
        if !row.pending_upstream.is_empty() {
            return SettlementCurrentness::PendingUpstream(&row.pending_upstream);
        }
        if !row.dirty_ordinals.is_empty() {
            return SettlementCurrentness::Dirty(&row.dirty_ordinals);
        }
        SettlementCurrentness::Clean
    }

    /// The native touch footprint includes dirty ordinals and pending upstream
    /// identities. A discontinuity or a missing retained row cannot establish
    /// disjointness. Read this from the positioned mark image without reopening
    /// currentness or copying its postings for every candidate.
    pub fn may_need_recomputation(&self, settlement: &RecordedSettlementIdentity) -> bool {
        self.admit_row(settlement, ReadBasis::Retained)
            .map_or(true, |row| {
                row.verification_requirement.is_some()
                    || !row.dirty_ordinals.is_empty()
                    || !row.pending_upstream.is_empty()
            })
    }

    fn admit_row(
        &self,
        settlement: &RecordedSettlementIdentity,
        read_basis: ReadBasis,
    ) -> Result<&SettlementMarks, SettlementCurrentness<'_>> {
        let Some(row) = self.state.settlements.get(settlement) else {
            return Err(SettlementCurrentness::FullVerificationRequired(
                FullVerificationReason::MissingSettlement,
            ));
        };
        if row.facts.for_comparison().is_none() {
            return Err(SettlementCurrentness::FullVerificationRequired(
                FullVerificationReason::ComputationSuperseded,
            ));
        }
        let basis = &row.read_basis;
        if basis.runtime_instance_id() != self.selected.runtime_instance_id() {
            return Err(SettlementCurrentness::Foreign);
        }
        if basis.branch_id() != self.selected.branch_id() {
            return Err(SettlementCurrentness::FullVerificationRequired(
                FullVerificationReason::DifferentBranch,
            ));
        }
        if self.observed_position < basis.position() {
            return Err(SettlementCurrentness::FullVerificationRequired(
                FullVerificationReason::BeforeReadBasis,
            ));
        }
        if read_basis == ReadBasis::Superseded {
            // Authentic paired equality replaces this row's source proof.
            // Its old delivery epoch and requirements cannot veto the
            // terminal; provenance still precedes this consequence.
            return Err(SettlementCurrentness::Clean);
        }
        let retained_at_current = basis.position() == self.current_position
            && basis.root_id() == self.current_root_id
            && basis.commit_id() == self.current_commit_id;
        let retained_in_history =
            self.retained
                .past
                .get(&basis.position())
                .is_some_and(|historical| {
                    historical.root_id == basis.root_id()
                        && historical.commit_id == basis.commit_id()
                });
        if !retained_at_current && !retained_in_history {
            return Err(SettlementCurrentness::FullVerificationRequired(
                FullVerificationReason::RetainedDeliveryGap,
            ));
        }
        if row.delivery_epoch != self.state.delivery_epoch {
            return Err(SettlementCurrentness::FullVerificationRequired(
                self.state
                    .last_discontinuity
                    .unwrap_or(FullVerificationReason::RetainedDeliveryGap),
            ));
        }
        Ok(row)
    }

    pub fn computation_payload_bytes(&self, identity: &RecordedSettlementIdentity) -> Option<u64> {
        let row = self.state.settlements.get(identity)?;
        row.facts
            .postconditions()
            .retained_resident_bytes()?
            .checked_sub(row.facts.postconditions().retained_storage_bytes()?)
    }
    pub fn computation_projection(
        &self,
        identity: &RecordedSettlementIdentity,
        facts: &super::super::RetainedSourceFacts,
    ) -> Option<super::settlement::PostingComputationStorage> {
        let row = self.state.settlements.get(identity)?;
        row.facts
            .same_binding(facts)
            .then(|| super::settlement::PostingComputationStorage {
                projection: Arc::clone(&row.posting_projection),
            })
    }
    pub fn computation_frontier(
        &self,
        identity: &RecordedSettlementIdentity,
        facts: &super::super::RetainedSourceFacts,
    ) -> Option<im::OrdSet<usize>> {
        if !matches!(
            self.currentness(identity),
            SettlementCurrentness::Clean | SettlementCurrentness::Dirty(_)
        ) {
            return None;
        }
        let row = self.state.settlements.get(identity)?;
        if !row.facts.same_binding(facts) {
            return None;
        }
        row.computation_frontier.clone()
    }

    /// Resolve an exact consumed identity through the actor's versioned
    /// stable-equality chain. The old row stays dirty; only output evidence
    /// may consume a clean certified successor consequence.
    pub fn equal_output_currentness(
        &self,
        identity: &RecordedSettlementIdentity,
    ) -> Result<EqualOutputCurrentness, worth_relational::facade::mvcc::CompanionPreflightStop>
    {
        let Some(first) = self.state.equal_links.get(identity) else {
            return Ok(EqualOutputCurrentness::NoConsequence);
        };
        if first.next.is_none() {
            return Ok(EqualOutputCurrentness::NoConsequence);
        }

        if let SettlementCurrentness::FullVerificationRequired(_) | SettlementCurrentness::Foreign =
            self.row_currentness(identity, ReadBasis::Superseded)
        {
            return Ok(EqualOutputCurrentness::FullVerificationRequired);
        }
        let mut current = identity;
        let mut latest = None;
        let mut hops = 0usize;
        loop {
            hops = hops.checked_add(1).ok_or(
                worth_relational::facade::mvcc::CompanionPreflightStop::WorkCounterOverflow,
            )?;
            if hops > self.state.equal_links.len() {
                return Ok(EqualOutputCurrentness::FullVerificationRequired);
            }

            let Some(link) = self.state.equal_links.get(current) else {
                return Ok(EqualOutputCurrentness::FullVerificationRequired);
            };
            let Some(next) = &link.next else {
                return Ok(match self.currentness(current) {
                    SettlementCurrentness::Clean => EqualOutputCurrentness::CanonicallyEqualClean(
                        latest.expect("a certified equality has a successor"),
                    ),
                    SettlementCurrentness::Dirty(_) | SettlementCurrentness::PendingUpstream(_) => {
                        EqualOutputCurrentness::Pending
                    }
                    SettlementCurrentness::FullVerificationRequired(_)
                    | SettlementCurrentness::Foreign => {
                        EqualOutputCurrentness::FullVerificationRequired
                    }
                });
            };

            if self
                .state
                .equal_links
                .get(next)
                .is_none_or(|following| following.prior.as_deref() != Some(current))
            {
                return Ok(EqualOutputCurrentness::FullVerificationRequired);
            }
            latest = Some(Arc::clone(next));
            current = next;
        }
    }
}

mod court_doors_for_test;
