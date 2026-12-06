//! The selected receipt is bound to its own Native capture across acknowledgement.
use std::sync::Mutex;
use worth_relational::facade::durability::{
    OpaqueCapturedCheckpointSubject, RelationalDurableOwnedReadRefusal,
};
use worth_store::physical_runtime::{AnchoredRecordMembership, AnchoredRecordVersion};
use worth_store_relational::RelationalCheckpointSelectionSource;

#[derive(Debug, Default)]
pub(super) struct GlobalCheckpointSelection {
    selected: Mutex<Option<Selected>>,
}

#[derive(Debug)]
struct Selected {
    subject: OpaqueCapturedCheckpointSubject,
    receipt: AnchoredRecordMembership,
}

impl GlobalCheckpointSelection {
    pub(super) fn select(
        &self,
        subject: OpaqueCapturedCheckpointSubject,
        receipt: AnchoredRecordMembership,
    ) {
        *self
            .selected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Selected { subject, receipt });
    }

    pub(super) fn clear(&self) {
        self.selected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }
}

impl RelationalCheckpointSelectionSource for GlobalCheckpointSelection {
    fn selected_version(
        &self,
        subject: &OpaqueCapturedCheckpointSubject,
    ) -> Result<Option<AnchoredRecordVersion>, RelationalDurableOwnedReadRefusal> {
        let selected = self
            .selected
            .try_lock()
            .map_err(|_| RelationalDurableOwnedReadRefusal::Busy)?;
        Ok(selected
            .as_ref()
            .filter(|entry| entry.subject.same_capture(subject))
            .map(|entry| entry.receipt.version()))
    }

    fn selected_membership(
        &self,
        subject: &OpaqueCapturedCheckpointSubject,
    ) -> Option<AnchoredRecordMembership> {
        let selected = self
            .selected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        selected
            .as_ref()
            .filter(|entry| entry.subject.same_capture(subject))
            .map(|entry| entry.receipt.clone())
    }
}
