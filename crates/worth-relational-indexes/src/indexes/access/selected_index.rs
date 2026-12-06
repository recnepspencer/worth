//! Immutable index handles and the resident basis used to verify their rows.
use crate::branch::history::retention::selected_snapshot::VisibilitySnapshotBasis;
use crate::branch::indexes::data::SharedDerivedIndexGeneration;
use crate::branch::indexes::retained_definition::RetainedDerivedIndexDefinition;
use crate::branch::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation;
use crate::branch::snapshots::data::SnapshotHandle;
use crate::branch::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
use crate::branch::visibility::snapshot_states::resident_basis::ResidentVisibilitySnapshotBasis;
use smallvec::SmallVec;
use worth_relational_branch::internal_port::branch::root_snapshot_custody::VisibilityProjectionViewOwnerPort as _;
use worth_relational_contracts::internal_port::identity::data::primitives::VersionId;
use worth_relational_contracts::internal_port::indexes::data::definition::DerivedIndexId;

#[derive(Clone, Debug)]
pub struct PinnedIndex {
    pub definition: RetainedDerivedIndexDefinition,
    pub selection: PinnedIndexSelection,
}

#[derive(Clone, Debug)]
pub enum PinnedIndexSelection {
    Materialized(SharedDerivedIndexGeneration),
    /// The exact basis certifies that this index has no entries.
    Empty,
    Unavailable,
}

impl PinnedIndexSelection {
    /// For contracts that require a generation payload and its identity.
    pub fn materialized(&self) -> Option<&SharedDerivedIndexGeneration> {
        match self {
            Self::Materialized(generation) => Some(generation),
            Self::Empty | Self::Unavailable => None,
        }
    }
}

/// An ordered selection of immutable index handles. A scalar lookup carries
/// its one handle inline; larger selections retain logarithmic lookup.
#[derive(Clone, Debug, Default)]
pub struct PinnedIndexes(SmallVec<[(DerivedIndexId, PinnedIndex); 1]>);

impl PinnedIndexes {
    pub fn pin(
        definitions: impl IntoIterator<Item = (DerivedIndexId, RetainedDerivedIndexDefinition)>,
        mut select: impl FnMut(DerivedIndexId, &RetainedDerivedIndexDefinition) -> PinnedIndexSelection,
    ) -> Self {
        let mut selection: SmallVec<[_; 1]> = definitions.into_iter().collect();
        selection.sort_by_key(|(index, _)| *index);
        selection.dedup_by(|later, earlier| {
            if later.0 == earlier.0 {
                // Keep the last validated definition of a repeated id.
                std::mem::swap(later, earlier);
                true
            } else {
                false
            }
        });
        Self(
            selection
                .into_iter()
                .map(|(index, definition)| {
                    let selection = select(index, &definition);
                    (
                        index,
                        PinnedIndex {
                            definition,
                            selection,
                        },
                    )
                })
                .collect(),
        )
    }

    pub fn get(&self, index: &DerivedIndexId) -> Option<&PinnedIndex> {
        let position = self
            .0
            .binary_search_by_key(index, |(index, _)| *index)
            .ok()?;
        Some(&self.0[position].1)
    }
}

pub struct PinnedIndexLookup<'pin> {
    pub snapshot: &'pin SnapshotHandle,
    pub resident: &'pin ResidentVisibilitySnapshotBasis,
    pub runtime_identity: u64,
    pub current_version: VersionId,
    pub instrumentation: &'pin RuntimeInstrumentation,
    pub indexes: &'pin PinnedIndexes,
}

impl PinnedIndexLookup<'_> {
    pub(super) fn selected_index(&self, index: DerivedIndexId) -> Option<&PinnedIndex> {
        self.indexes.get(&index)
    }

    pub(super) fn project_snapshot(
        &self,
        snapshot: &SnapshotHandle,
    ) -> Option<VisibilityProjectionView> {
        (self.snapshot == snapshot).then(|| {
            VisibilityProjectionView::from_resident_basis(
                self.resident,
                self.runtime_identity,
                self.current_version,
                self.instrumentation,
            )
        })
    }

    pub(super) fn basis(&self) -> &VisibilitySnapshotBasis {
        self.resident.basis()
    }
}

/// Access a committed payload already carried by the selected pin.
pub(super) fn admit_pinned_generation<E>(
    selected: Option<&PinnedIndex>,
    unavailable: impl FnOnce() -> E,
) -> Result<&SharedDerivedIndexGeneration, E> {
    selected
        .and_then(|index| index.selection.materialized())
        .ok_or_else(unavailable)
}

pub(super) fn certify_parity<E>(
    mode: crate::branch::indexes::data::bounded_entity_field_lookup::BoundedIndexParityMode,
    instrumentation: &RuntimeInstrumentation,
    certify: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    use crate::branch::indexes::data::bounded_entity_field_lookup::BoundedIndexParityMode;
    if mode == BoundedIndexParityMode::Certification {
        certify()?;
        instrumentation.count_query_index_parity_verification();
    }
    Ok(())
}
