//! How a shown record is named: by key, or by a coordinate the host seals.

use worth_foundational::facade::{
    AspectValue, AuthoritativeRecordAspectState, ContractValidatedAspectValueView,
};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::RelationalBorrowedRecordReadDenial;
use worth_relational::facade::storage::RecordLifecycleState;

use super::super::super::policies::FieldRef;
use super::super::super::records::referenced;
use super::super::super::WorthQueryBranchMergeDenial as Denial;
use super::super::{WorthQueryInspectedKey, WorthQueryInspectedTarget};
use super::Reader;

impl Reader<'_, '_, '_> {
    /// The record `id` names, where it is live and would itself be shown.
    pub(super) fn resolve(
        &self,
        id: EntityId,
    ) -> Result<Option<WorthQueryInspectedTarget>, Denial> {
        self.view
            .read_exact_entity_state(self.execution, id, |metadata, state| {
                let live = metadata.entity_id == id
                    && metadata.lifecycle == RecordLifecycleState::Live
                    && self.layout.is_application_entity_kind(metadata.kind_id);
                live.then(|| self.target(metadata.kind_id, id, state))
                    .flatten()
            })
            .map(Option::flatten)
            .map_err(|cause| match cause {
                RelationalBorrowedRecordReadDenial::ExactBasisRequired => Denial::RecordUnreadable,
                RelationalBorrowedRecordReadDenial::Execution(cause) => Denial::Read(cause),
            })
    }

    /// How a live record of `kind` is named, where it may be shown: never an
    /// emergency-elevation record unless the whole product is, and, of a covered
    /// kind, only one that holds every key it is reached by.
    pub(super) fn target(
        &self,
        kind: KindId,
        id: EntityId,
        state: Option<&AuthoritativeRecordAspectState>,
    ) -> Option<WorthQueryInspectedTarget> {
        let whole = self.inspection.is_whole();
        if !self.inspection.inspects(kind) || (!whole && self.elevation.entity(kind, state)) {
            return None;
        }
        let columns = self.inspection.reaches.get(&kind).map(Vec::as_slice);
        let mut reaches = Vec::new();
        for (at, column) in columns.unwrap_or_default() {
            match held(state, column) {
                Some(key) => reaches.push((*at, key)),
                None if whole => {}
                None => return None,
            }
        }
        let unique = |(locator, _)| FieldRef::of(locator);
        let column = columns
            .and_then(|columns| columns.first().map(|(_, column)| column.clone()))
            .or_else(|| self.layout.unique_columns(kind).find_map(unique));
        // A key that is itself a reference would show an identity.
        let key = column.and_then(|column| held(state, &column));
        let key = key.filter(|key| referenced(key).is_none());
        let key = key.map(WorthQueryInspectedKey::Unique);
        let key = key.or_else(|| whole.then(|| WorthQueryInspectedKey::Keyless(coordinate(id))))?;
        Some(WorthQueryInspectedTarget {
            entity: self.layout.entity_name(kind)?.to_owned(),
            key,
            reaches,
        })
    }
}

/// The value a record holds in one column, where it holds one.
pub(super) fn held(
    state: Option<&AuthoritativeRecordAspectState>,
    column: &FieldRef,
) -> Option<AspectValue> {
    let value = state?.aspects().get(&column.aspect)?;
    let ContractValidatedAspectValueView::Struct(held) = value.view() else {
        return None;
    };
    let mut fields = held.fields();
    let (_, value) = fields.find(|(field, _)| **field == column.field)?;
    (!matches!(value, AspectValue::Null)).then(|| value.clone())
}

/// A keyless record's coordinate, for the host to seal. Never shown as such.
fn coordinate(id: EntityId) -> [u8; 24] {
    let mut bytes = [0; 24];
    bytes[..8].copy_from_slice(&id.partition_value_u64().to_le_bytes());
    bytes[8..16].copy_from_slice(&id.local_slot_value().to_le_bytes());
    bytes[16..].copy_from_slice(&u64::from(id.generation_value()).to_le_bytes());
    bytes
}
