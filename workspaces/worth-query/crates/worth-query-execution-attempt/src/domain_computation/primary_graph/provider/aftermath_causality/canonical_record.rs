//! Descriptive canonical facts survive optional source availability.
use super::*;
use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial;
use worth_relational::facade::history::CommitId;
use {
    crate::domain_computation::application_aftermath::{
        WorthQueryCorrectionSourceCoordinates, WorthQueryCorrectionSourceMember,
    },
    worth_query_execution_lineage::facade::aftermath_causal_role::WorthQueryAftermathCausalRole,
};
pub mod borrowed;
pub(super) use borrowed::matches_reverse;

pub use worth_query_execution_lineage::facade::primary_graph::provider::aftermath_causality::WorthQueryCanonicalCorrectionFact;

pub fn read(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryAftermathCausalityLayout,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    entity: worth_relational::facade::identity::EntityId,
    owner: worth_foundational::facade::WorldOwnerCoordinate,
) -> Result<WorthQueryCanonicalCorrectionFact, WorthQueryAftermathCausalityReadDenial> {
    let fields = required_fields(layout)?;
    let aspect = layout.key_locator.aspect().aspect_key().clone();
    let scope = ProjectionAspectScope::from_requirements([ProjectionAspectRequirement::fields(
        aspect.clone(),
        fields.clone(),
    )]);
    let view = runtime
        .read_truth()
        .project_snapshot(snapshot)
        .ok_or(WorthQueryAftermathCausalityReadDenial::Unavailable)?;
    let row = view
        .entity_record_with_projection_scope(execution, entity, scope, |record| {
            (record.kind_id() == layout.entity_kind
                && record.lifecycle() == RecordLifecycleState::Live)
                .then(|| {
                    (
                        record.created_at_version(),
                        fields
                            .iter()
                            .map(|field| record.aspect_field_value(&aspect, field).cloned())
                            .collect::<Vec<_>>(),
                    )
                })
        })
        .map_err(aftermath_read_stop)?
        .ok_or(WorthQueryAftermathCausalityReadDenial::Unavailable)?;
    // Canonical fields are written once, at birth. The one later revision a
    // fact may carry is a navigation that rematerialized it as a companion
    // record (tree-based undo's ruling (u)): that selection copies the
    // retained original payload into its original slot, and its canonical
    // envelope names the fact.
    let mut restored = None;
    for locator in canonical_locators(layout) {
        let revision = view
            .entity_field_revision(
                execution,
                entity,
                &crate::domain_computation::primary_graph::observations::authoritative(locator),
            )
            .map_err(aftermath_read_stop)?
            .map(|revision| revision.version());
        let consistent = match revision {
            None => false,
            Some(version) if version == row.0 => true,
            Some(version) => match restored {
                Some((at, restores)) if at == version => restores,
                _ => {
                    let restores = restores_companion(runtime, execution, version, entity)?;
                    restored = Some((version, restores));
                    restores
                }
            },
        };
        if !consistent {
            return Err(WorthQueryAftermathCausalityReadDenial::InconsistentCanonicalRelationships);
        }
    }
    decode(runtime, entity, row, owner)
}

/// Whether the commit at `version` is an owned-graph selection that
/// rematerialized `entity` as a companion record.
fn restores_companion(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    version: VersionId,
    entity: worth_relational::facade::identity::EntityId,
) -> Result<bool, WorthQueryAftermathCausalityReadDenial> {
    let Some(commit) = runtime
        .history()
        .immutable_commit_receipt_for_version(version)
    else {
        return Ok(false);
    };
    let envelope = runtime
        .replay_commit_envelope(execution, commit.commit_id)
        .map_err(|cause| aftermath_read_stop(cause.into()))?;
    Ok(matches!(
        envelope.map(|envelope| envelope.authority_kind()),
        Some(worth_relational::facade::replay::CanonicalCommitAuthorityKind::OwnedGraphSelection(selection))
            if selection.restores_companion(entity)
    ))
}

pub(super) fn decode(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    entity: worth_relational::facade::identity::EntityId,
    (version, values): AftermathCausalityRecord,
    owner: worth_foundational::facade::WorldOwnerCoordinate,
) -> Result<WorthQueryCanonicalCorrectionFact, WorthQueryAftermathCausalityReadDenial> {
    use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial::Unavailable;
    let role = match number(&values, 1)? {
        3 => WorthQueryAftermathCausalRole::RecordedReverse,
        4 => WorthQueryAftermathCausalRole::RecordedReapply,
        _ => return Err(Unavailable),
    };
    let child = runtime
        .history()
        .immutable_commit_receipt_for_version(version)
        .ok_or(Unavailable)?;
    let parent = runtime
        .history()
        .immutable_commit_receipt(CommitId(number(&values, 3)?))
        .ok_or(Unavailable)?;
    if parent.branch_id.0 != string(&values, 2)? || child.parents.as_slice() != [parent.commit_id] {
        return Err(Unavailable);
    }
    let source = coordinates(runtime, &values, 5, owner)?.ok_or(Unavailable)?;
    let root = coordinates(runtime, &values, 10, owner)?.ok_or(Unavailable)?;
    let selected = coordinates(runtime, &values, 15, owner)?;
    let active = coordinates(runtime, &values, 20, owner)?;
    let prior = coordinates(runtime, &values, 25, owner)?;
    let shape = match role {
        WorthQueryAftermathCausalRole::RecordedReverse => {
            selected.is_none()
                && active.is_none()
                && values[30].as_ref() == Some(&lineage_fields::selector(&root))
                && values[31].as_ref() == Some(&lineage_fields::selector(&source))
                && values[32].is_none()
        }
        WorthQueryAftermathCausalRole::RecordedReapply => {
            selected.is_some()
                && active.is_some()
                && prior == active
                && values[30].is_none()
                && values[31].is_none()
                && values[32].as_ref()
                    == active
                        .as_ref()
                        .map(|active| lineage_fields::consumption_selector(active.relational()))
                        .as_ref()
        }
    };
    if !shape {
        return Err(Unavailable);
    }
    Ok(WorthQueryCanonicalCorrectionFact {
        role,
        parent,
        child,
        record: RecordRef::Entity(entity),
        source,
        root,
        selected,
        active,
        prior,
    })
}

fn coordinates(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    values: &AftermathCausalityValues,
    start: usize,
    owner: worth_foundational::facade::WorldOwnerCoordinate,
) -> Result<Option<WorthQueryCorrectionSourceCoordinates>, WorthQueryAftermathCausalityReadDenial> {
    use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial::Unavailable;
    if values[start..start + 5].iter().all(Option::is_none) {
        return Ok(None);
    }
    if number(values, start)? != owner.row_owner_number() {
        return Err(Unavailable);
    }
    let relational = runtime
        .history()
        .immutable_commit_receipt(CommitId(number(values, start + 3)?))
        .ok_or(Unavailable)?;
    if relational.branch_id.0 != string(values, start + 2)? {
        return Err(Unavailable);
    }
    let member =
        WorthQueryCorrectionSourceMember::parse(&string(values, start + 4)?).ok_or(Unavailable)?;
    Ok(Some(WorthQueryCorrectionSourceCoordinates::new(
        owner,
        number(values, start + 1)?,
        relational,
        member,
    )))
}
fn number(
    values: &AftermathCausalityValues,
    index: usize,
) -> Result<u64, WorthQueryAftermathCausalityReadDenial> {
    values
        .get(index)
        .and_then(Option::as_ref)
        .and_then(as_u64)
        .ok_or(WorthQueryAftermathCausalityReadDenial::Unavailable)
}
fn string(
    values: &AftermathCausalityValues,
    index: usize,
) -> Result<String, WorthQueryAftermathCausalityReadDenial> {
    match values.get(index).and_then(Option::as_ref) {
        Some(AspectValue::String(InternedString::Stored(value))) => {
            let value = value.as_string();
            Ok(value.clone())
        }
        Some(AspectValue::String(InternedString::Raw(value))) => Ok(value.clone()),
        _ => Err(WorthQueryAftermathCausalityReadDenial::Unavailable),
    }
}
