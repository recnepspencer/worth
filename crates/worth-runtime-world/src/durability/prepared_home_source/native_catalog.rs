//! Translate only owner-validated World lineage into descriptive Native axes.
use crate::durability::{
    RecoveredCustodyDisposition, WorldCheckpointImage, WorldDurableMediumDenial as Medium,
    WorldReadmissionDenial as Denial, WorldRecord,
};
use std::sync::Arc;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_foundational::Sha256Digest;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational::facade::{
    durability::{
        RelationalWorldCatalogDenial, RelationalWorldEffectCoordinates as Coordinates,
        RelationalWorldOriginalDescription, RelationalWorldSourceCatalog,
        RelationalWorldSourceDescription as Source,
    },
    history::CommitId,
    publication::PatchStreamPosition,
};

pub(in crate::durability) fn prepare(
    image: &WorldCheckpointImage,
    request: &ExecutionRequest<'_, '_>,
    selected_checkpoint: Option<Arc<RelationalWorldSourceCatalog>>,
) -> Result<Arc<RelationalWorldSourceCatalog>, Denial> {
    let mut sources: ExecutionOrderedMap<_, Source> = ExecutionOrderedMap::default();
    // A step's reference selects an earlier commit at a new Relational state,
    // so it is sourced by its reference, not by its commit.
    let mut steps: ExecutionOrderedMap<_, Source> = ExecutionOrderedMap::default();
    let source_of = |steps: &ExecutionOrderedMap<_, Source>,
                     sources: &ExecutionOrderedMap<_, Source>,
                     head: &crate::durability::DurableWorldHead| {
        steps
            .get(&(head.incarnation, head.generation))
            .or_else(|| sources.get(&head.commit))
            .cloned()
            .ok_or(Denial::MissingPredecessor)
    };
    let mut published = ExecutionOrderedMap::default();
    // Each exact reference appears after its source. Commit IDs alone do not
    // order a fork from a historical parent, and exact reuse shares a commit.
    for key in image.admitted_order.values() {
        let reference = image
            .references
            .get(key)
            .ok_or(Denial::MissingPredecessor)?;
        let (commit, source) = match &reference.record().record {
            WorldRecord::Branch {
                head, components, ..
            } => (head.commit, Source::Recorded(components.relational.clone())),
            WorldRecord::BranchCreated(created) => (
                created.intent.destination.commit,
                Source::Recorded(created.components.relational.clone()),
            ),
            WorldRecord::OpenAttempt(open) => {
                let occurrence = image
                    .occurrences
                    .get(&reference.event_position())
                    .ok_or(Denial::MissingPredecessor)?;
                let source = match occurrence.relational() {
                    Some(evidence) => {
                        let coordinates = Coordinates::from_recorded(
                            CommitId(evidence.commit),
                            PatchStreamPosition(evidence.position),
                            CanonicalDigestId::new(evidence.digest),
                        );
                        published
                            .insert_cloned_native_for_request(
                                &open.association.attempt(),
                                &coordinates,
                                *request,
                            )
                            .map_err(|cause| Denial::Medium(Medium::Ordered(cause)))?;
                        Source::Published(coordinates)
                    }
                    None => source_of(&steps, &sources, &open.expected)?,
                };
                (open.commit, source)
            }
            WorldRecord::Navigated(step) => {
                let source = Source::Navigated {
                    prior: Box::new(source_of(&steps, &sources, &step.expected)?),
                    selected: Box::new(
                        sources
                            .get(&step.selected.commit)
                            .ok_or(Denial::MissingPredecessor)?
                            .clone(),
                    ),
                };
                steps
                    .insert_cloned_native_for_request(
                        &(step.selected.incarnation, step.selected.generation),
                        &source,
                        *request,
                    )
                    .map_err(|cause| Denial::Medium(Medium::Ordered(cause)))?;
                continue;
            }
            WorldRecord::Owner { .. }
            | WorldRecord::Occurrence { .. }
            | WorldRecord::Released { .. }
            | WorldRecord::Continued { .. }
            | WorldRecord::PlannedSignalLeg(_)
            | WorldRecord::CreationIntent(_)
            | WorldRecord::CreationReleased { .. }
            | WorldRecord::BranchClosed { .. }
            | WorldRecord::ReferencePolicy(_)
            | WorldRecord::RootAdopted { .. }
            | WorldRecord::HistoryRetired { .. } => return Err(Denial::BranchLineage),
        };
        sources
            .insert_cloned_native_for_request(&commit, &source, *request)
            .map_err(|cause| Denial::Medium(Medium::Ordered(cause)))?;
    }
    let mut originals = ExecutionRequestArrayBuilder::allocate(
        *request,
        image
            .opens
            .values()
            .filter(|open| open.component_intent.changes_relational())
            .count(),
    )
    .map_err(|cause| Denial::Medium(Medium::Backing(cause)))?;
    for open in image.opens.values() {
        if !open.component_intent.changes_relational() {
            continue;
        }
        let source = source_of(&steps, &sources, &open.expected)?;
        let source_disposed = image.retired_history.contains_key(&open.expected.commit);
        let disposition = image.dispositions.get(&open.association.attempt());
        let fate = image
            .original_fate(open.association.attempt())
            .ok_or(Denial::MissingPredecessor)?;
        let (effect, receipt) = if let Some(effect) = published.get(&open.association.attempt()) {
            (Some(*effect), None)
        } else {
            match disposition.map(|value| value.disposition()) {
                None | Some(RecoveredCustodyDisposition::Continued) => (None, None),
                Some(RecoveredCustodyDisposition::Released(evidence)) => (
                    evidence.as_ref().map(|e| {
                        Coordinates::from_recorded(
                            e.receipt().commit_id,
                            PatchStreamPosition(e.position()),
                            CanonicalDigestId::new(*e.digest()),
                        )
                    }),
                    evidence.as_ref().map(|e| e.receipt()),
                ),
            }
        };
        let association =
            super::super::encode_association(request, &open.association).map_err(Denial::Medium)?;
        let caller = CanonicalDigestId::new({
            let mut digest = Sha256Digest::default();
            digest.update(association.elements());
            digest.finish()
        });
        originals
            .push(
                RelationalWorldOriginalDescription::from_recorded(
                    request, caller, source, fate, effect, receipt,
                )
                .map_err(catalog_denial)?
                .with_source_disposed(source_disposed),
            )
            .map_err(|cause| Denial::Medium(Medium::Backing(cause)))?;
    }
    let live_heads_count = image
        .heads
        .values()
        .filter(|head| !image.retired_history.contains_key(&head.fields().2))
        .count();
    let mut heads = ExecutionRequestArrayBuilder::allocate(*request, live_heads_count)
        .map_err(|cause| Denial::Medium(Medium::Backing(cause)))?;
    for head in image.heads.values() {
        if image.retired_history.contains_key(&head.fields().2) {
            continue;
        }
        let (_, incarnation, commit, generation) = head.fields();
        let source = steps
            .get(&(incarnation, generation))
            .or_else(|| sources.get(&commit))
            .ok_or(Denial::MissingPredecessor)?;
        heads
            .push(source.clone())
            .map_err(|cause| Denial::Medium(Medium::Backing(cause)))?;
    }
    RelationalWorldSourceCatalog::from_recorded(
        request,
        originals
            .seal()
            .map_err(|cause| Denial::Medium(Medium::Backing(cause)))?,
        heads
            .seal()
            .map_err(|cause| Denial::Medium(Medium::Backing(cause)))?,
        selected_checkpoint,
    )
    .map_err(catalog_denial)
}
fn catalog_denial(cause: RelationalWorldCatalogDenial) -> Denial {
    Denial::Medium(match cause {
        RelationalWorldCatalogDenial::Request(cause) => Medium::Request(cause),
        RelationalWorldCatalogDenial::CapacityOverflow => Medium::Unavailable,
    })
}
