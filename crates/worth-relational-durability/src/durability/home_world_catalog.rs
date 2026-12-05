//! World-selected source descriptions grant nothing without the actual Home seal.
use contracts::history::data::commit_receipt::RelationalCommitReceipt;
use contracts::history::data::coordinates::CommitId;
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use std::sync::Arc;
use worth_execution::{
    ExecutionArray, ExecutionMemoryReservation, ExecutionRequest, WorkCeilingDenial,
};
use worth_foundational::WorldOriginalFate;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational_branch::internal_port::branch::recorded_basis::RecordedRelationalComponentReference;
use worth_relational_contracts::internal_port as contracts;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationalWorldEffectCoordinates {
    commit: CommitId,
    position: PatchStreamPosition,
    digest: CanonicalDigestId,
}
impl RelationalWorldEffectCoordinates {
    pub fn from_recorded(
        commit: CommitId,
        position: PatchStreamPosition,
        digest: CanonicalDigestId,
    ) -> Self {
        Self {
            commit,
            position,
            digest,
        }
    }
    pub fn commit(&self) -> CommitId {
        self.commit
    }
    pub fn position(&self) -> PatchStreamPosition {
        self.position
    }
    pub fn digest(&self) -> &CanonicalDigestId {
        &self.digest
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelationalWorldSourceDescription {
    Recorded(RecordedRelationalComponentReference),
    Published(RelationalWorldEffectCoordinates),
    /// A step World journaled from the state `prior` describes to the commit
    /// `selected` names, before Relational moved. It resolves to the branch
    /// state recovery holds right after that step, or to `prior` when the
    /// branch never took it; World then completes the step.
    Navigated {
        prior: Box<RelationalWorldSourceDescription>,
        selected: Box<RelationalWorldSourceDescription>,
    },
}
#[derive(Debug)]
pub struct RelationalWorldOriginalDescription {
    caller: CanonicalDigestId,
    source: RelationalWorldSourceDescription,
    fate: WorldOriginalFate,
    effect: Option<RelationalWorldEffectCoordinates>,
    receipt: Option<RelationalCommitReceipt>,
    source_disposed: bool,
    _receipt_memory: Option<ExecutionMemoryReservation>,
}
impl RelationalWorldOriginalDescription {
    pub fn from_recorded(
        request: &ExecutionRequest<'_, '_>,
        caller: CanonicalDigestId,
        source: RelationalWorldSourceDescription,
        fate: WorldOriginalFate,
        effect: Option<RelationalWorldEffectCoordinates>,
        receipt: Option<&RelationalCommitReceipt>,
    ) -> Result<Self, RelationalWorldCatalogDenial> {
        let bytes = match receipt {
            Some(receipt) => u64::try_from(receipt.branch_id.0.len())
                .map_err(|_| RelationalWorldCatalogDenial::CapacityOverflow)?,
            None => 0,
        };
        let memory = request
            .reserve_retained_memory(bytes)
            .map_err(RelationalWorldCatalogDenial::Request)?;
        Ok(Self {
            caller,
            source,
            fate,
            effect,
            receipt: receipt.cloned(),
            source_disposed: false,
            _receipt_memory: memory,
        })
    }
    pub fn with_source_disposed(mut self, source_disposed: bool) -> Self {
        self.source_disposed = source_disposed;
        self
    }
    pub fn source_disposed(&self) -> bool {
        self.source_disposed
    }
    pub fn caller(&self) -> &CanonicalDigestId {
        &self.caller
    }
    pub fn source(&self) -> &RelationalWorldSourceDescription {
        &self.source
    }
    pub fn fate(&self) -> WorldOriginalFate {
        self.fate
    }
    pub fn effect(&self) -> Option<RelationalWorldEffectCoordinates> {
        self.effect
    }
    pub fn receipt(&self) -> Option<&RelationalCommitReceipt> {
        self.receipt.as_ref()
    }
}
/// Same immutable DATA on Native replay and later complete World readmission.
#[derive(Debug)]
pub struct RelationalWorldSourceCatalog {
    selected_checkpoint: Option<Arc<RelationalWorldSourceCatalog>>,
    originals: ExecutionArray<RelationalWorldOriginalDescription>,
    heads: ExecutionArray<RelationalWorldSourceDescription>,
    _memory: Option<ExecutionMemoryReservation>,
}
impl RelationalWorldSourceCatalog {
    pub fn from_recorded(
        request: &ExecutionRequest<'_, '_>,
        originals: ExecutionArray<RelationalWorldOriginalDescription>,
        heads: ExecutionArray<RelationalWorldSourceDescription>,
        selected_checkpoint: Option<Arc<RelationalWorldSourceCatalog>>,
    ) -> Result<Arc<Self>, RelationalWorldCatalogDenial> {
        let bytes =
            worth_foundational::allocation_layout::arc_layout(std::alloc::Layout::new::<Self>())
                .expect("the fixed catalog layout fits the target pointer width")
                .size();
        let memory = request
            .reserve_retained_memory(bytes as u64)
            .map_err(RelationalWorldCatalogDenial::Request)?;
        Ok(Arc::new(Self {
            selected_checkpoint,
            originals,
            heads,
            _memory: memory,
        }))
    }
    /// The World image at the same selected Home checkpoint, before its tails.
    pub fn selected_checkpoint(&self) -> Option<&Self> {
        self.selected_checkpoint.as_deref()
    }
    pub fn originals(&self) -> &[RelationalWorldOriginalDescription] {
        self.originals.elements()
    }
    pub fn heads(&self) -> &[RelationalWorldSourceDescription] {
        self.heads.elements()
    }
}

#[derive(Debug)]
pub enum RelationalWorldCatalogDenial {
    Request(WorkCeilingDenial),
    CapacityOverflow,
}
