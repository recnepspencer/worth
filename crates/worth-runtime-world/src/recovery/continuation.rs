/// Actions that a retained owner-effect record can explicitly permit. None of
/// these actions is an implicit rollback or a product publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductUnpublishedNextAction {
    SettleOwnerEffects,
    ContinueOriginalPublication,
    ReleaseObligations,
    Inspect,
    ReopenRequired,
    StartFreshCompositePublication,
    CloseOwner,
}

/// A typed recovery seam; it carries allowed next actions but no authority to
/// promote a partial record to performed publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryContinuationContract {
    actions: super::product_unpublished::RetainedNextActions,
}

impl RecoveryContinuationContract {
    pub(crate) fn new(actions: &[ProductUnpublishedNextAction]) -> Self {
        Self {
            actions: super::product_unpublished::RetainedNextActions::from_slice(actions),
        }
    }

    pub fn actions(&self) -> &[ProductUnpublishedNextAction] {
        self.actions.as_slice()
    }
}
