//! Build the key projection once per exact field basis and use ordered seeks
//! for pages and batch membership. Field bindings define the key order.

use std::any::TypeId;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationReadableScalarValueBinding, ApplicationSchema,
    fragment::RecordSelection,
};
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::{
    ScopeKeyIndex, ScopeKeyIndexKey,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_lineage::facade::primary_graph::WorthQueryPrimaryGraph;
use worth_query_execution_lineage::facade::domain_computation::primary_graph::invariant_projection::read_basis::{
    CapturedReadFootprint, ReadFootprintRecorder,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::authorization::RelationalAuthorizationObservationDenial;
use worth_relational::facade::runtime::{ProjectionAspectRequirement, ProjectionAspectScope, RelationalRuntime};
use worth_relational::facade::storage::RecordLifecycleState;

use super::reach::{GovernedReach, ResolvedAsker};
use super::{Denial, WorthQueryEligibilityBasis, WorthQueryScopeEligibilityQuestion};
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::eligibility::prepared::{
    foreign_runtime, with_relational,
};
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

use crate::domain_computation::primary_graph::resolution::WorthQueryCandidatePrincipalRefusal;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryEntityResolutionDenial, WorthQueryEntityResolutionDenialKind,
        WorthQueryEntityResolutionRefusalKind, WorthQueryPrimaryGraphApplicationRuntime,
        WorthQuerySelectedProductOperation,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

#[derive(Default)]
pub(super) struct ReachableKeys {
    index: Option<Arc<ScopeKeyIndex>>,
    pub(super) reused_cache: bool,
}

impl ReachableKeys {
    fn keys(&self) -> &[AspectValue] {
        self.index.as_deref().map_or(&[], ScopeKeyIndex::keys)
    }

    pub(super) fn len(&self) -> usize {
        self.keys().len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.keys().is_empty()
    }

    /// O(log N) decoded comparisons per candidate.
    pub(super) fn contains<Field>(&self, candidate: &Field::Value) -> bool
    where
        Field: RecordSelection,
        Field::Value: Ord,
    {
        self.keys()
            .binary_search_by(|raw| decode::<Field>(raw).cmp(candidate))
            .is_ok()
    }

    /// O(log N + K) decoded keys and O(K) result storage.
    pub(super) fn page<Field>(
        &self,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> (Vec<Field::Value>, bool)
    where
        Field: RecordSelection,
        Field::Value: Ord,
    {
        let keys = self.keys();
        let start = after.map_or(0, |cursor| {
            keys.partition_point(|raw| &decode::<Field>(raw) <= cursor)
        });
        let remaining = &keys[start..];
        let window = &remaining[..remaining.len().min(width.get())];
        (
            window.iter().map(decode::<Field>).collect(),
            remaining.len() > window.len(),
        )
    }
}

fn decode<Field: RecordSelection>(raw: &AspectValue) -> Field::Value {
    <Field::Binding as ApplicationReadableScalarValueBinding>::decode(raw)
        .expect("index keys passed this exact field binding's decoder at construction")
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn reachable_keys<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<Result<ReachableKeys, WorthQueryCandidatePrincipalRefusal>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Ord,
    {
        let (execution, head, pinned, requirement, asker_state, mut native) =
            self.prepare_scope_reach(phase, basis, asker, request, question)?;
        let principal = match asker_state {
            ResolvedAsker::Admitted(id) => id,
            ResolvedAsker::Refused(refusal) => return Ok(Err(refusal)),
        };
        let subject = pinned.as_ref().unwrap_or(&head);
        let Some(reach) = self.resolve_governed_subject_reach(
            &execution,
            subject,
            pinned.is_some(),
            principal,
            requirement,
            &mut native,
        )?
        else {
            return Ok(Ok(ReachableKeys::default()));
        };
        let mut reachable = ReachableKeys {
            index: None,
            reused_cache: reach.reused_cache,
        };
        if !reach.base.is_empty() {
            let field = question.field();
            let column = subject.record_selection(field).map_err(Denial::Scope)?;
            let aspect = column.recipe().locus().aspect();
            let commit = subject
                .product()
                .observation()
                .basis()
                .relational_basis()
                .observation()
                .commit_id();
            let key = ScopeKeyIndexKey::new(
                (
                    field.entity(),
                    Arc::from(aspect),
                    field.field(),
                    TypeId::of::<Field::Binding>(),
                ),
                &reach.base,
            );
            let cache = self.runtime.authorization.subject_reach_cache();
            reachable.index = with_relational(
                self,
                &execution,
                &mut native,
                field.entity(),
                |graph, relational| {
                    if let Some(index) = cache.scope_key_index(
                        &key,
                        &reach.ceilings,
                        (&execution, relational, commit),
                    ) {
                        return Ok(Some(index));
                    }
                    let Some((keys, footprint)) = build_scope_key_index(
                        (graph, relational),
                        &execution,
                        subject,
                        field,
                        aspect,
                        request,
                        &reach,
                    )?
                    else {
                        return Ok(None);
                    };
                    Ok(Some(cache.keep_scope_key_index(
                        key,
                        &reach.base,
                        &reach.ceilings,
                        (commit, keys, footprint),
                    )))
                },
            )?;
            if reachable.index.is_none() {
                return Err(Denial::Scope(WorthQueryEntityResolutionDenial::new(
                    WorthQueryEntityResolutionDenialKind::Refused(
                        WorthQueryEntityResolutionRefusalKind::FieldNotInstalled,
                    ),
                    field.field(),
                )));
            }
        }
        Ok(Ok(reachable))
    }
}

/// Cold fill at the selected snapshot. Read only the governed reach set
/// and order distinct keys by the application's comparator once.
fn build_scope_key_index<Schema, Field>(
    (graph, relational): (&WorthQueryPrimaryGraph, &RelationalRuntime),
    execution: &ExecutionRequest<'_, '_>,
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    field: Field,
    aspect: &str,
    request: &WorthQueryRequestScope,
    reach: &GovernedReach,
) -> Result<
    Option<(Vec<AspectValue>, Option<CapturedReadFootprint>)>,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Field: RecordSelection,
    Field::Value: Ord,
{
    let Some(locator) = graph
        .layout_ref()
        .field_locator(field.entity(), aspect, field.field())
    else {
        return Ok(None);
    };
    let [field_key] = locator.field_path().fields() else {
        return Ok(None);
    };
    let snapshot = selected
        .request_basis()
        .application_basis()
        .snapshot_handle();
    let aspect_key = locator.aspect().aspect_key().clone();
    let projection =
        ProjectionAspectScope::from_requirements([ProjectionAspectRequirement::fields(
            aspect_key.clone(),
            [field_key.clone()],
        )]);
    let view = relational
        .read_truth()
        .project_snapshot(snapshot)
        .ok_or_else(|| foreign_runtime(field.entity()))?;
    let recorder = ReadFootprintRecorder::default();
    let mut keys = BTreeMap::new();
    for &entity in reach.base.iter() {
        admit_request(request, field.field())?;
        if !reach.allows_scope(entity) {
            continue;
        }
        recorder.field(entity, locator);
        let key = view
            .entity_record_with_projection_scope(execution, entity, projection.clone(), |record| {
                if record.lifecycle() != RecordLifecycleState::Live {
                    return None;
                }
                let raw = record
                    .observe_aspect_field(&aspect_key, field_key)?
                    .value()?;
                let key =
                    <Field::Binding as ApplicationReadableScalarValueBinding>::decode(raw).ok()?;
                Some((key, raw.clone()))
            })
            .map_err(|cause| {
                WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                    field.field(),
                    RelationalAuthorizationObservationDenial::Execution(cause),
                )
            })?;
        if let Some((key, raw)) = key {
            keys.entry(key).or_insert(raw);
        }
    }
    Ok(Some((keys.into_values().collect(), recorder.finish())))
}
