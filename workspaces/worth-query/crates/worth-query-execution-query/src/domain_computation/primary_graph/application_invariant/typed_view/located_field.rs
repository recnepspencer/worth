//! A stored field of one entity version, located by its installed coordinate.
use super::{
    map_structural_error, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantReadView, WorthQueryInvariantAccessDenial,
};
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, ContractValidatedAspectValueView,
};

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    /// The value at `locator` for `entity` in this view, if stored.
    pub(crate) fn located_value<Entity>(
        &self,
        entity: &WorthQueryApplicationInvariantEntity<Schema, Entity>,
        locator: &AspectFieldLocator,
    ) -> Result<Option<AspectValue>, WorthQueryInvariantAccessDenial> {
        self.check_entity(entity, entity.kind)?;
        let state = self
            .aspects
            .entity_aspect_state(entity.entity_id)
            .map_err(|error| map_structural_error(error, "entity aspect state"))?;
        self.reads.field();
        let Some(aspect) = state.get(locator.aspect().aspect_key()) else {
            return Ok(None);
        };
        Ok(match aspect.view() {
            ContractValidatedAspectValueView::Struct(fields) => locator
                .field_path()
                .fields()
                .first()
                .and_then(|key| fields.get(key))
                .cloned(),
            ContractValidatedAspectValueView::Scalar(value) => Some(value.clone()),
        })
    }
}

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    /// An access refusal for a value this view could not decode.
    pub(crate) fn invalid_value(subject: &str) -> WorthQueryInvariantAccessDenial {
        super::denial(
            super::WorthQueryInvariantAccessDenialKind::InvalidValue,
            subject,
        )
    }

    /// A handle for an entity identity the caller learned from this commit.
    pub(crate) fn entity_handle<Entity>(
        &self,
        entity_id: worth_relational::facade::identity::EntityId,
        kind: worth_relational::facade::identity::KindId,
    ) -> WorthQueryApplicationInvariantEntity<Schema, Entity> {
        self.entity(entity_id, kind)
    }

    /// Whether the entity exists in this view.
    pub(crate) fn is_visible<Entity>(
        &self,
        entity: &WorthQueryApplicationInvariantEntity<Schema, Entity>,
    ) -> bool {
        matches!(
            self.relations.readable_entity_kind(entity.entity_id),
            Ok(Some(_))
        )
    }
}

impl<Schema> super::WorthQueryApplicationInvariantContext<'_, '_, Schema> {
    /// The Relational branch and commit the proposal would publish.
    pub fn proposal_head(
        &self,
    ) -> Option<(
        worth_relational::facade::history::BranchId,
        worth_relational::facade::history::CommitId,
    )> {
        self.lower.proposal_head()
    }
}
