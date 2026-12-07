use super::selected_index::{PinnedIndex, PinnedIndexLookup};
use crate::branch::indexes::data::bounded_entity_field_lookup::BoundedIndexParityMode;
use crate::branch::indexes::data::bounded_related_entity_ordered_lookup::{
    BoundedRelatedEntityOrderedLookupDenial, BoundedRelatedEntityOrderedLookupDenialKind,
    BoundedRelatedEntityOrderedLookupDenialOwnerPort as _,
    BoundedRelatedEntityOrderedLookupOutcome,
    BoundedRelatedEntityOrderedLookupOutcomeOwnerPort as _,
    BoundedRelatedEntityOrderedLookupRequest,
};
use crate::branch::indexes::data::DerivedIndexEntries;
use crate::contracts::indexes::data::definition::DerivedIndexKind;
use crate::contracts::indexes::data::related_entity_ordering::{
    RelatedEntityEndpoint, RelatedEntityOrderingBoundary,
    RelatedEntityOrderingBoundaryOwnerPort as _, RelatedEntityOrderingEntry,
    RelatedEntityOrderingField,
};

use super::super::projected_field_values::compare_related_entries;

pub fn lookup(
    read: PinnedIndexLookup<'_>,
    request: BoundedRelatedEntityOrderedLookupRequest,
    parity_mode: BoundedIndexParityMode,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<BoundedRelatedEntityOrderedLookupOutcome, BoundedRelatedEntityOrderedLookupDenial> {
    let snapshot = request.snapshot();
    let projection = read.project_snapshot(snapshot).ok_or_else(|| {
        denial(
            BoundedRelatedEntityOrderedLookupDenialKind::SnapshotUnavailable,
            &request,
        )
    })?;
    let source =
        super::super::projected_field_values::IndexProjectionSource::exact(&projection)
            .expect(/* Proof: The owner-admitted snapshot/current projection is built from an exact retained root; speculative projections do not reach this index entry point. */ "resolved snapshot projection must carry an exact basis");
    let prepared = prepare_related_lookup(read.selected_index(request.index_id()), &request)?;
    let page = select_page(
        execution.work_ledger(),
        &prepared.parent_entries(execution),
        prepared.contract.ordering(),
        &request,
    )?;
    verify_entries(execution, &source, &prepared.contract, &page.rows)?;
    let outcome = outcome_from_page(prepared.generation_id, page, parity_mode);
    super::selected_index::certify_parity(parity_mode, read.instrumentation, || {
        certify_storage_parity(execution, &source, &prepared.contract, &outcome)
    })?;
    read.instrumentation.count_query_index_path();
    Ok(outcome)
}

/// The generation this lookup is pinned to, carried by shared ownership so the
/// entries stay readable without retaining the index subsystem lock.
pub(super) struct PreparedRelatedLookup<'request> {
    pub(super) generation_id: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    pub(super) generation: std::sync::Arc<crate::branch::indexes::data::DerivedIndexGeneration>,
    pub(super) contract: RelatedLookupContract<'request>,
}

impl PreparedRelatedLookup<'_> {
    fn parent_entries(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> crate::contracts::indexes::data::entry_map::DerivedIndexRows<RelatedEntityOrderingEntry>
    {
        let DerivedIndexEntries::RelatedEntityOrdering(entries) = &self.generation.entries else {
            return Default::default();
        };
        execution.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
        entries
            .get(&self.contract.parent)
            .cloned()
            .unwrap_or_default()
    }
}

/// The lookup shape this request is bound to, holding its definition by shared
/// ownership so the ordering fields outlive the subsystem read that found them.
pub(super) struct RelatedLookupContract<'request> {
    definition: crate::branch::indexes::retained_definition::RetainedDerivedIndexDefinition,
    relation_kind: crate::contracts::identity::data::primitives::KindId,
    parent_endpoint: RelatedEntityEndpoint,
    child_kind: crate::contracts::identity::data::primitives::KindId,
    parent: crate::contracts::identity::data::record_ids::EntityId,
    request: &'request BoundedRelatedEntityOrderedLookupRequest,
}

impl RelatedLookupContract<'_> {
    pub(super) fn ordering(&self) -> &[RelatedEntityOrderingField] {
        let DerivedIndexKind::RelatedEntityOrdering { ordering, .. } = &self.definition.kind else {
            return &[];
        };
        ordering
    }
}

pub(super) fn prepare_related_lookup<'request>(
    selected: Option<&PinnedIndex>,
    request: &'request BoundedRelatedEntityOrderedLookupRequest,
) -> Result<PreparedRelatedLookup<'request>, BoundedRelatedEntityOrderedLookupDenial> {
    let contract = resolve_related_lookup_contract(selected, request)?;
    let generation = super::selected_index::admit_pinned_generation(selected, || {
        denial(
            BoundedRelatedEntityOrderedLookupDenialKind::ExactGenerationUnavailable,
            request,
        )
    })?
    .to_arc();
    if request
        .expected_generation()
        .is_some_and(|expected| expected != generation.generation_id)
    {
        return Err(denial(
            BoundedRelatedEntityOrderedLookupDenialKind::ExpectedGenerationMismatch,
            request,
        ));
    }
    if !matches!(
        generation.entries,
        DerivedIndexEntries::RelatedEntityOrdering(_)
    ) {
        return Err(denial(
            BoundedRelatedEntityOrderedLookupDenialKind::WrongIndexKind,
            request,
        ));
    }
    Ok(PreparedRelatedLookup {
        generation_id: generation.generation_id,
        generation,
        contract,
    })
}

fn resolve_related_lookup_contract<'request>(
    selected: Option<&PinnedIndex>,
    request: &'request BoundedRelatedEntityOrderedLookupRequest,
) -> Result<RelatedLookupContract<'request>, BoundedRelatedEntityOrderedLookupDenial> {
    let definition = selected
        .map(|index| index.definition.clone())
        .ok_or_else(|| {
            denial(
                BoundedRelatedEntityOrderedLookupDenialKind::IndexNotInstalled,
                request,
            )
        })?;
    let DerivedIndexKind::RelatedEntityOrdering {
        relation_kind,
        parent_endpoint,
        child_kind,
        ..
    } = &definition.kind
    else {
        return Err(denial(
            BoundedRelatedEntityOrderedLookupDenialKind::WrongIndexKind,
            request,
        ));
    };
    if *child_kind != request.child_kind() {
        return Err(denial(
            BoundedRelatedEntityOrderedLookupDenialKind::WrongIndexKind,
            request,
        ));
    }
    let (relation_kind, parent_endpoint, child_kind) =
        (*relation_kind, *parent_endpoint, *child_kind);
    Ok(RelatedLookupContract {
        definition,
        relation_kind,
        parent_endpoint,
        child_kind,
        parent: request.parent_entity_id(),
        request,
    })
}

struct SelectedPage {
    rows: Vec<RelatedEntityOrderingEntry>,
    has_more: bool,
    seek_comparison_count: usize,
}

fn select_page(
    ledger: Option<&worth_execution::WorkLedgerSink>,
    entries: &crate::contracts::indexes::data::entry_map::DerivedIndexRows<
        RelatedEntityOrderingEntry,
    >,
    ordering: &[RelatedEntityOrderingField],
    request: &BoundedRelatedEntityOrderedLookupRequest,
) -> Result<SelectedPage, BoundedRelatedEntityOrderedLookupDenial> {
    let mut seek_comparison_count = 0;
    let start = match request.after() {
        None => 0,
        Some(boundary) => entries
            .binary_search_by(|entry| {
                if let Some(ledger) = ledger {
                    ledger.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
                }
                seek_comparison_count += 1;
                compare_related_entries(entry, boundary.entry(), ordering)
            })
            .map(|index| index + 1)
            .map_err(|_| {
                denial(
                    BoundedRelatedEntityOrderedLookupDenialKind::ForeignBoundary,
                    request,
                )
            })?,
    };
    let available = entries.len().saturating_sub(start);
    let returned = available.min(request.page_width());
    Ok(SelectedPage {
        rows: (start..start + returned)
            .map(|i| {
                if let Some(ledger) = ledger {
                    ledger.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
                }
                entries.get(i).expect(/* Proof: Page bounds and posting offsets were checked against these same immutable retained rows; no row mutation occurs during page extraction. */ "bounded page index").clone()
            })
            .collect(),
        has_more: available > returned,
        seek_comparison_count,
    })
}

fn outcome_from_page(
    generation_id: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    page: SelectedPage,
    parity_mode: BoundedIndexParityMode,
) -> BoundedRelatedEntityOrderedLookupOutcome {
    let child_entity_ids = page
        .rows
        .iter()
        .map(RelatedEntityOrderingEntry::child_entity_id)
        .collect();
    let next_boundary = page
        .has_more
        .then(|| {
            page.rows
                .last()
                .map(RelatedEntityOrderingBoundary::from_entry)
        })
        .flatten();
    BoundedRelatedEntityOrderedLookupOutcome::new(
        generation_id,
        child_entity_ids,
        next_boundary,
        page.rows.len() + page.seek_comparison_count,
        page.seek_comparison_count,
        parity_mode,
    )
}

fn verify_entries(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    projection: &super::super::projected_field_values::IndexProjectionSource<'_>,
    contract: &RelatedLookupContract<'_>,
    entries: &[RelatedEntityOrderingEntry],
) -> Result<(), BoundedRelatedEntityOrderedLookupDenial> {
    for entry in entries {
        let relation = projection
            .with_relation(execution, entry.relation_id(), Clone::clone)
            .map_err(|cause| {
                denial(
                    BoundedRelatedEntityOrderedLookupDenialKind::Execution(cause),
                    contract.request,
                )
            })?
            .ok_or_else(|| corrupt(contract.request))?;
        let (observed_parent, observed_child) = match contract.parent_endpoint {
            RelatedEntityEndpoint::SourceParent => (relation.source, relation.target),
            RelatedEntityEndpoint::TargetParent => (relation.target, relation.source),
        };
        if relation.kind.kind_id != contract.relation_kind
            || observed_parent != contract.parent
            || observed_child != entry.child_entity_id()
            || projection
                .with_entity(execution, observed_child, |record| record.kind.kind_id)
                .map_err(|cause| {
                    denial(
                        BoundedRelatedEntityOrderedLookupDenialKind::Execution(cause),
                        contract.request,
                    )
                })?
                != Some(contract.child_kind)
        {
            return Err(corrupt(contract.request));
        }
        let values = contract
            .ordering()
            .iter()
            .map(|field| {
                super::super::projected_field_values::entity_aspect_field_ordering_value(
                    execution,
                    projection,
                    observed_child,
                    field.locator(),
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|cause| {
                denial(
                    BoundedRelatedEntityOrderedLookupDenialKind::Execution(cause),
                    contract.request,
                )
            })?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| corrupt(contract.request))?;
        if !values
            .iter()
            .zip(entry.ordering_values())
            .all(|(value, expected)| value == expected.value())
            || values.len() != entry.ordering_values().len()
        {
            return Err(corrupt(contract.request));
        }
    }
    Ok(())
}

fn certify_storage_parity(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    projection: &super::super::projected_field_values::IndexProjectionSource<'_>,
    contract: &RelatedLookupContract<'_>,
    indexed: &BoundedRelatedEntityOrderedLookupOutcome,
) -> Result<(), BoundedRelatedEntityOrderedLookupDenial> {
    let storage = super::super::projected_field_values::ordered_children_for_parent(
        execution,
        projection,
        contract.relation_kind,
        contract.parent_endpoint,
        contract.child_kind,
        contract.ordering(),
        contract.parent,
    )
    .map_err(|cause| {
        denial(
            BoundedRelatedEntityOrderedLookupDenialKind::Execution(cause),
            contract.request,
        )
    })?;
    let expected = select_page(None, &storage.into(), contract.ordering(), contract.request)?;
    let expected = outcome_from_page(indexed.generation_id(), expected, indexed.parity_mode());
    if expected.child_entity_ids() == indexed.child_entity_ids()
        && expected.next_boundary() == indexed.next_boundary()
    {
        Ok(())
    } else {
        Err(denial(
            BoundedRelatedEntityOrderedLookupDenialKind::StorageParityMismatch,
            contract.request,
        ))
    }
}

fn corrupt(
    request: &BoundedRelatedEntityOrderedLookupRequest,
) -> BoundedRelatedEntityOrderedLookupDenial {
    denial(
        BoundedRelatedEntityOrderedLookupDenialKind::CorruptIndexEntries,
        request,
    )
}

pub fn denial(
    kind: BoundedRelatedEntityOrderedLookupDenialKind,
    request: &BoundedRelatedEntityOrderedLookupRequest,
) -> BoundedRelatedEntityOrderedLookupDenial {
    BoundedRelatedEntityOrderedLookupDenial::new(kind, request.index_id())
}
