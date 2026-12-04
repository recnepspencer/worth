//! A speculative preflight cell has no readable lookup projection until Native cutover.
use super::CompanionBranchCell;
use super::PublicationCompanionPreflight;
use super::ReservedCompanionBranchCell;
use std::sync::{Arc, OnceLock, Weak};
use worth_relational_branch::internal_port::branch::projection_view::companion_slot::CompanionBranchCellCore;
use worth_relational_contracts::internal_port::mvcc::publication::companion::preflight_stop::CompanionPreflightStop;

pub(in crate::internal_port::mvcc::publication::companion) struct PublicationCellAdmission {
    cell: OnceLock<Arc<CompanionBranchCellCore>>,
    pending: Weak<CompanionBranchCellCore>,
}
impl PublicationCellAdmission {
    pub(in crate::internal_port::mvcc::publication::companion) fn installed(
        &self,
        cell: &Arc<CompanionBranchCellCore>,
    ) {
        // The exact non-cloneable effect reaches this only after its head comparison.
        // OnceLock publication performs no allocation or caller callback.
        let _ = self.cell.set(Arc::clone(cell));
    }
}

/// Only Native may make this prepared Source cell visible at its placement.
pub(in crate::internal_port::mvcc::publication::companion) struct PreparedManagedSourceCell {
    cell: CompanionBranchCell<worth_relational_branch::internal_port::validation::candidate_source::image::ManagedIndexBranchImage>,
    admission: Arc<PublicationCellAdmission>,
}
impl PreparedManagedSourceCell {
    pub(in crate::internal_port::mvcc::publication::companion) fn new(
        cell: CompanionBranchCell<worth_relational_branch::internal_port::validation::candidate_source::image::ManagedIndexBranchImage>,
    ) -> Self {
        let admission = Arc::new(PublicationCellAdmission {
            cell: OnceLock::new(),
            pending: Arc::downgrade(&cell.core),
        });
        Self { cell, admission }
    }
    pub(in crate::internal_port::mvcc::publication::companion) fn lookup_slot(
        &self,
    ) -> CompanionBranchCellSlot<worth_relational_branch::internal_port::validation::candidate_source::image::ManagedIndexBranchImage>{
        CompanionBranchCellSlot {
            source: SlotSource::Cutover(Arc::clone(&self.admission)),
        }
    }
    pub(in crate::internal_port::mvcc::publication::companion) fn installed(&self) {
        self.admission.installed(&self.cell.core);
    }
    pub(in crate::internal_port::mvcc::publication::companion) fn metadata_bytes() -> Option<usize>
    {
        worth_foundational::allocation_layout::arc_bytes::<PublicationCellAdmission>()
    }
}

/// Preflight custody bound to its creator. It cannot read or edit a published image.
pub struct PreparedCompanionBranchCell<T: Send + Sync + 'static> {
    cell: CompanionBranchCell<T>,
    admission: Arc<PublicationCellAdmission>,
    candidate_id: u64,
}
impl<T: Send + Sync + 'static> PreparedCompanionBranchCell<T> {
    pub(in crate::internal_port::mvcc::publication::companion) fn new_selected(
        binding: &super::super::preflight::CandidateCompanionBinding,
        initial: Arc<T>,
    ) -> Self {
        let cell = CompanionBranchCell::new_selected(binding, initial);
        let pending = Arc::downgrade(&cell.core);
        Self {
            cell,
            admission: Arc::new(PublicationCellAdmission {
                cell: OnceLock::new(),
                pending,
            }),
            candidate_id: binding.candidate_id,
        }
    }
    pub fn reserve_preflight(
        &self,
        context: &PublicationCompanionPreflight<'_>,
    ) -> Result<ReservedCompanionBranchCell<T>, CompanionPreflightStop> {
        if context.candidate_id() != self.candidate_id {
            return Err(CompanionPreflightStop::RegistrationChanged);
        }
        let mut reserved = self.cell.reserve_preflight(context)?;
        reserved.publication_admission = Some(Arc::clone(&self.admission));
        Ok(reserved)
    }
    /// Retaining this slot retains no candidate cell. Abort leaves it empty.
    pub fn lookup_slot(&self) -> CompanionBranchCellSlot<T> {
        CompanionBranchCellSlot {
            source: SlotSource::Cutover(Arc::clone(&self.admission)),
        }
    }
}

enum SlotSource<T: Send + Sync + 'static> {
    Head(CompanionBranchCell<T>),
    Cutover(Arc<PublicationCellAdmission>),
}
/// A Query lookup can obtain a cell only from Native head admission or successful cutover.
pub struct CompanionBranchCellSlot<T: Send + Sync + 'static> {
    source: SlotSource<T>,
}
impl<T: Send + Sync + 'static> Clone for CompanionBranchCellSlot<T> {
    fn clone(&self) -> Self {
        Self {
            source: match &self.source {
                SlotSource::Head(cell) => SlotSource::Head(cell.clone()),
                SlotSource::Cutover(admission) => SlotSource::Cutover(Arc::clone(admission)),
            },
        }
    }
}
impl<T: Send + Sync + 'static> CompanionBranchCellSlot<T> {
    /// Identity comparison for the owner's exact pending lookup cleanup.
    pub fn same_registration(&self, other: &Self) -> bool {
        match (&self.source, &other.source) {
            (SlotSource::Head(a), SlotSource::Head(b)) => Arc::ptr_eq(&a.core, &b.core),
            (SlotSource::Cutover(a), SlotSource::Cutover(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn admitted(&self) -> Option<CompanionBranchCell<T>> {
        match &self.source {
            SlotSource::Head(cell) => Some(cell.clone()),
            SlotSource::Cutover(admission) => {
                admission.cell.get().map(|core| CompanionBranchCell {
                    core: Arc::clone(core),
                    _payload: std::marker::PhantomData,
                })
            }
        }
    }
    /// The admitted cell a publication's preflight edits: one whose image
    /// still selects the branch head the publication extends. A branch head
    /// that moved without a publication (a workspace undo or redo) leaves the
    /// cell's image behind; `None` then, and the participant starts a fresh
    /// cell at that head, as for a new branch or after reopen.
    pub fn selected_for_preflight(
        &self,
        context: &PublicationCompanionPreflight<'_>,
    ) -> Option<CompanionBranchCell<T>> {
        self.admitted()
            .filter(|cell| selects_head(&cell.core, context))
    }
    /// True only when an unpublished preflight cutover slot has expired with
    /// no admitted cell and no live pending candidate retaining its core.
    pub fn is_expired_pending(&self) -> bool {
        match &self.source {
            SlotSource::Head(_) => false,
            SlotSource::Cutover(admission) => {
                admission.cell.get().is_none()
                    && admission.pending.upgrade().is_none()
                    && admission.cell.get().is_none()
            }
        }
    }
    /// Adopt a live, unpublished first candidate's exact cell. Native validates
    /// the runtime, branch, registration and expected head before rebinding the
    /// prepared wrapper to this candidate. Its topology pin admits one writer;
    /// a second in-flight effect receives TopologyPending without replacing the
    /// shared lookup. Once every candidate drops, the weak pending core expires.
    pub fn pending_for_preflight(
        &self,
        context: &mut PublicationCompanionPreflight<'_>,
    ) -> Result<Option<PreparedCompanionBranchCell<T>>, CompanionPreflightStop> {
        context.checkpoint()?;
        let SlotSource::Cutover(admission) = &self.source else {
            return Ok(None);
        };
        if let Some(core) = admission.cell.get() {
            // An admitted cell its head left behind: the caller starts afresh.
            if !selects_head(core, context) {
                return Ok(None);
            }
            return Err(CompanionPreflightStop::SelectedSourceMismatch);
        }
        let Some(core) = admission.pending.upgrade() else {
            return Ok(None);
        };
        context.validate_cell(&core)?;
        let cell = CompanionBranchCell {
            core,
            _payload: std::marker::PhantomData,
        };
        let image = cell.read_image();
        if image.root_id() != context.expected_root_id()
            || image.commit_id() != context.expected_commit_id()
        {
            // The first cutover can update its image just before admitting
            // the lookup. A live slot is never replaced during that window.
            return Err(CompanionPreflightStop::SelectedSourceMismatch);
        }
        Ok(Some(PreparedCompanionBranchCell {
            cell,
            admission: Arc::clone(admission),
            candidate_id: context.candidate_id(),
        }))
    }
}
impl<T: Send + Sync + 'static> CompanionBranchCell<T> {
    pub fn into_lookup_slot(self) -> CompanionBranchCellSlot<T> {
        CompanionBranchCellSlot {
            source: SlotSource::Head(self),
        }
    }
}

/// Whether `core`'s image is the head `context`'s publication extends.
fn selects_head(
    core: &CompanionBranchCellCore,
    context: &PublicationCompanionPreflight<'_>,
) -> bool {
    let current = core.read_image();
    current.image().root_id() == context.expected_root_id()
        && current.image().commit_id() == context.expected_commit_id()
}
