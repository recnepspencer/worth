//! Reconstruct provenance from authenticated history before replay installs output ownership.
use std::collections::BTreeSet;
use std::sync::Arc;
use crate::identity::data::RelationId;
use worth_execution::{ExecutionRequest, MapKernelContext};

use super::history_request::{RetirementHistoryInputs, RuntimeHistoryRequest};
use super::{charge, CodecRetirementClosureStop as Stop};
use crate::branch::basis::AdmittedRelationalBranchBasis;
use crate::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelope, CanonicalCommitEnvelopeBody, CanonicalOutputPublication,
    OutputOriginHistory,
};
use crate::history::data::{CommitId, RequiredOutputRoutePosition};
use crate::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;

mod edit_writers;

pub fn authenticate(
    execution: &ExecutionRequest<'_, '_>,
    durable: &CanonicalCommitEnvelopeBody,
    predecessor: &AdmittedRelationalBranchBasis,
    inputs: RetirementHistoryInputs<'_>,
    mut settlement_predecessor_relations: Option<&mut BTreeSet<RelationId>>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), Stop> {
    let runtime = RuntimeHistoryRequest::new(inputs, execution);
    let current = durable.validate_output_origins(context)?;
    let root = &predecessor.owner_inner().root;
    let schema = root.schema_authority();
    let mut history = OutputOriginHistory::default();
    execution
        .in_scope(|lease| {
            let edit_writers = edit_writers::EditWriterRecords::open(durable, lease, context)?;
            for (ordinal, origin) in durable.output_origins().enumerate() {
                use CanonicalOutputPublication::*;
                charge(context, 1)?;
                let mut selected_route = || {
                    super::route_selection::select_at(
                        &runtime,
                        root.commit_id(),
                        &origin.meaning,
                        context,
                        lease,
                        schema,
                    )
                };
                let declared = match origin.publication {
                    Birth => {
                        if !matches!(
                            selected_route()?,
                            None | Some(RequiredOutputRoutePosition::HistoricalAbsence(_))
                        ) {
                            return Err("recorded output birth replaces an existing route".into());
                        }
                        continue;
                    }
                    BirthAfterCodecRetirement { retirement } => {
                        let selected = selected_route()?;
                        if selected != Some(RequiredOutputRoutePosition::CodecRetired(retirement)) {
                            return Err(
                                "output birth has a different codec retirement predecessor".into(),
                            );
                        }
                        continue;
                    }
                    Preserve { predecessor }
                    | AuthoredRetirement { predecessor }
                    | ProducerRetirement { predecessor } => predecessor,
                    AuthoredRestoration { .. } => continue, // The group authenticates its remapped routes.
                    HistoricalSelection { .. } => {
                        durable.validate_historical_selection_header(context)?;
                        super::historical_selection::antecedent(
                            runtime.input.canonical_history,
                            execution,
                            durable,
                            origin,
                            &mut history,
                            context,
                        )?;
                        continue;
                    }
                };
                let selected = selected_route()?;
                if selected != Some(RequiredOutputRoutePosition::Published(declared)) {
                    return Err(
                        "recorded output does not continue the current route on its predecessor"
                            .into(),
                    );
                }
                let frame = history
                    .by_commit(
                        declared,
                        &mut |commit| runtime.commit(commit),
                        execution,
                        context,
                    )?
                    .ok_or("recorded output predecessor is absent")?;
                let prior = frame.output_origin_for_route(&origin.meaning, context)?;
                super::publication_succession::validate_route(&runtime, current, prior, context)?;
                edit_writers.check_predecessor(ordinal, origin, prior, context)?;
                if matches!(origin.publication, Preserve { .. })
                    && let Some(relations) = settlement_predecessor_relations.as_deref_mut()
                {
                    charge(context, prior.relations.len())?;
                    relations.extend(prior.relations.iter().map(|edge| edge.id));
                }
            }
            if let Some(restoration) = durable.authored_source_restoration() {
                let retirement =
                    ancestor(&runtime, root.commit_id(), restoration.retirement, context)?;
                let retired = retirement
                    .authored_source_retirement()
                    .ok_or("restoration has no authored retirement")?;
                if retired.anchor != restoration.original_anchor
                    || retired.owned_members != restoration.owned_members
                    || !retired
                        .co_anchors
                        .iter()
                        .map(|(id, _)| *id)
                        .eq(restoration.co_anchors.iter().map(|(id, _)| *id))
                {
                    return Err("restoration changes retired anchor custody".into());
                }
                super::restoration_payload::validate_groups(
                    &runtime,
                    current,
                    &mut history,
                    context,
                    schema,
                )?;
            }
            super::producer_retirement::validate(&runtime, current, &mut history, context, schema)
        })
        .map_err(super::request)?
}

fn ancestor(
    runtime: &RuntimeHistoryRequest<'_, '_, '_>,
    mut next: Option<CommitId>,
    sought: CommitId,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<Arc<CanonicalCommitEnvelope>, Stop> {
    for _ in 0..runtime.input.projection.history.catalog_len() {
        charge(context, 1)?;
        let Some(commit) = next else { break };
        let frame = runtime
            .commit(commit)?
            .ok_or("output source ancestry is absent")?;
        if commit == sought {
            return Ok(frame);
        }
        next = frame.commit.parents.first().copied();
    }
    Err("recorded output source is outside predecessor ancestry".into())
}
