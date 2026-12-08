//! Many-to-many entity and relation lineage finalization over validated Phase 2
//! postures.

use crate::contracts::lineage::data::graph::assemble_lineage_node;
use crate::contracts::transactions::data::outcomes::transaction_commit_error::{
    TransactionCommitError, TransactionCommitErrorOwnerPort as _,
};
use std::collections::BTreeMap;

use crate::contracts::history::data::commit_receipt::RelationalCommitReceipt;
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::lineage::data::artifacts::decision_log::LineageDecisionLog;
use crate::contracts::lineage::data::artifacts::decision_records::{
    LineageDecisionKind, LineageDecisionRecord,
};
use crate::contracts::lineage::data::artifacts::event_batch::FinalizedLineageEventBatch;
use crate::contracts::lineage::data::artifacts::finalization_artifact::{
    LineageFinalizationArtifact, PreparedLineageFinalization,
};
use crate::contracts::lineage::data::events::LineageEventKind;
use crate::contracts::lineage::data::naming::{
    InstalledPersistentNameSchemeRegistry, PersistentNameBirthRecord,
};
use crate::contracts::lineage::data::postures::{
    LineageBasisView, LineagePostureClaim, LineageRecordTarget,
};
use crate::contracts::schema::data::RelationalSchemaRegistry;
use crate::contracts::transactions::data::intents::mutation_intent::MutationIntent;
use crate::contracts::transactions::data::primitives::RecordRef;
use crate::runtime::state::subsystems::lineage_identity::LineageIdentityAllocator;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

use super::posture_drafts::{build_posture_drafts, PostureEventDraft};
use super::posture_events::AssignedPostureEvent;
use super::posture_validation::{validate_commit_postures, ValidatedMergeTarget};
use super::selection_continuity::{rematerialized_entity, selection_postures};
use super::staged_effects::{entity_lineage, lineage_error};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::owned_graph_selection::CanonicalOwnedGraphSelection;

#[allow(clippy::too_many_arguments)]
pub fn prepare_posture_finalization(
    allocator: &LineageIdentityAllocator,
    staged: &WorkingState,
    commit: &RelationalCommitReceipt,
    merged_plan: &[MutationIntent],
    changed_records: &[RecordRef],
    scheme_registry: &InstalledPersistentNameSchemeRegistry,
    schema_registry: Option<&RelationalSchemaRegistry>,
    basis: &dyn LineageBasisView,
    postures: &[LineagePostureClaim],
    graph_selection: Option<&CanonicalOwnedGraphSelection>,
) -> Result<PreparedLineageFinalization, TransactionCommitError> {
    let mut validated = validate_commit_postures(
        staged,
        commit.version_id,
        changed_records,
        scheme_registry,
        schema_registry,
        basis,
        postures,
    )
    .map_err(TransactionCommitError::lineage_name_denial)?;
    let repairs = selection_postures(
        staged,
        basis,
        schema_registry,
        graph_selection,
        &mut validated,
    )?;
    let drafts = build_posture_drafts(
        staged,
        commit,
        merged_plan,
        changed_records,
        basis,
        &validated,
    )
    .map_err(TransactionCommitError::lineage_name_denial)?;

    let lineage_width = u64::try_from(drafts.required_lineage_ids)
        .map_err(|_| lineage_error("lineage id batch capacity exceeded u64".to_owned()))?;
    let event_width = u64::try_from(drafts.events.len())
        .map_err(|_| lineage_error("lineage event batch capacity exceeded u64".to_owned()))?;
    let (lineage_start, event_start) = allocator
        .reserve(lineage_width, event_width)
        .map_err(lineage_error)?;
    let lineage_end = lineage_start + lineage_width;

    let assigned = assign_posture_drafts(
        staged,
        drafts.events,
        lineage_start..lineage_end,
        &mut validated.minted_births,
    )
    .map_err(lineage_error)?;
    debug_assert!(
        validated.minted_births.is_empty(),
        "all verified persistent name births must attach to emitted Create events"
    );

    let mut entity_bindings: Vec<_> = repairs
        .into_iter()
        .map(|repair| (repair.entity_id, repair.lineage_id))
        .collect();
    let mut events = Vec::with_capacity(assigned.len());
    let mut decisions = Vec::with_capacity(assigned.len());
    let mut new_nodes = Vec::new();
    let mut new_relation_lineages = BTreeMap::new();
    let mut retirement_claim_event_ids = None;

    for (offset, item) in assigned.into_iter().enumerate() {
        if let Some((entity_id, lineage_id, install)) = item.entity_node {
            if install {
                entity_bindings.push((entity_id, lineage_id));
            }
            new_nodes.push(assemble_lineage_node(lineage_id, entity_id));
        }
        if let Some((relation_id, lineage_id)) = item.relation_lineage {
            new_relation_lineages.insert(relation_id, lineage_id);
        }
        let claimed_transition = offset < drafts.first_default_transition;
        let offset = u64::try_from(offset)
            .map_err(|_| lineage_error("lineage event batch capacity exceeded u64".to_owned()))?;
        let event_id = event_start
            .checked_add(offset)
            .ok_or_else(|| lineage_error("lineage event id allocator exhausted".to_owned()))?;
        if item.kind == LineageEventKind::Retire {
            let claims = retirement_claim_event_ids.get_or_insert_with(Vec::new);
            if claimed_transition {
                claims.push(event_id);
            }
        }
        let entity_id = rematerialized_entity(staged, commit.version_id, item.entity_node);
        let decision_kind = item.decision_kind.clone();
        let event = item.into_record(event_id, commit, entity_id);
        decisions.push(LineageDecisionRecord {
            branch_id: event.branch_id().clone(),
            kind: decision_kind,
            event_id: Some(event.event_id()),
            sources: event.sources().to_vec(),
            targets: event.targets().to_vec(),
        });
        events.push(event);
    }

    let relation_lineage_vec = new_relation_lineages
        .iter()
        .map(|(&rel, &lin)| (rel, lin))
        .collect();
    let artifact = LineageFinalizationArtifact::new(
        commit.branch_id.clone(),
        FinalizedLineageEventBatch::new(events),
        LineageDecisionLog::new(decisions),
    )
    .with_relation_lineages(relation_lineage_vec)
    .with_retirement_claim_event_ids(retirement_claim_event_ids);
    Ok(PreparedLineageFinalization::with_relation_lineages(
        artifact,
        new_nodes,
        new_relation_lineages,
    )
    .with_entity_bindings(entity_bindings))
}

fn assign_posture_drafts(
    staged: &WorkingState,
    drafts: Vec<PostureEventDraft>,
    mut reserved: std::ops::Range<u64>,
    minted_births: &mut BTreeMap<LineageRecordTarget, PersistentNameBirthRecord>,
) -> Result<Vec<AssignedPostureEvent>, String> {
    let mut created_lineages: BTreeMap<LineageRecordTarget, LineageId> = BTreeMap::new();
    let mut assigned = Vec::with_capacity(drafts.len());

    for draft in drafts {
        let item = match draft {
            PostureEventDraft::Create {
                target,
                existing_lineage_id,
                kept_name,
            } => {
                let lineage_id = match existing_lineage_id {
                    Some(id) => id,
                    None => LineageId(reserved.next().ok_or_else(|| {
                        "lineage id reservation did not cover posture plan".to_owned()
                    })?),
                };
                created_lineages.insert(target, lineage_id);
                let (entity_node, relation_lineage) = match target {
                    LineageRecordTarget::Entity(entity_id) => (
                        Some((entity_id, lineage_id, existing_lineage_id.is_none())),
                        None,
                    ),
                    LineageRecordTarget::Relation(relation_id) => {
                        (None, Some((relation_id, lineage_id)))
                    }
                };
                AssignedPostureEvent {
                    kind: LineageEventKind::Create,
                    decision_kind: LineageDecisionKind::CreateAccepted,
                    subject: target.subject(),
                    sources: Vec::new(),
                    targets: vec![lineage_id],
                    entity_node,
                    relation_lineage,
                    name_birth: minted_births.remove(&target),
                    kept_name,
                }
            }
            PostureEventDraft::Restore {
                target,
                source_lineage,
                name,
                existing_lineage_id,
            } => {
                let lineage_id = match existing_lineage_id {
                    Some(id) => id,
                    None => LineageId(reserved.next().ok_or_else(|| {
                        "lineage id reservation did not cover posture plan".to_owned()
                    })?),
                };
                if lineage_id == source_lineage {
                    return Err("restore target lineage must differ from retired source".to_owned());
                }
                created_lineages.insert(target, lineage_id);
                let (entity_node, relation_lineage) = match target {
                    LineageRecordTarget::Entity(entity_id) => (
                        Some((entity_id, lineage_id, existing_lineage_id.is_none())),
                        None,
                    ),
                    LineageRecordTarget::Relation(relation_id) => {
                        (None, Some((relation_id, lineage_id)))
                    }
                };
                AssignedPostureEvent {
                    kind: LineageEventKind::Restore,
                    decision_kind: LineageDecisionKind::RestoreAccepted,
                    subject: target.subject(),
                    sources: vec![source_lineage],
                    targets: vec![lineage_id],
                    entity_node,
                    relation_lineage,
                    name_birth: None,
                    kept_name: Some(name),
                }
            }
            PostureEventDraft::Retire {
                subject,
                lineage_id,
            } => AssignedPostureEvent {
                kind: LineageEventKind::Retire,
                decision_kind: LineageDecisionKind::RetireAccepted,
                subject,
                sources: vec![lineage_id],
                targets: Vec::new(),
                entity_node: None,
                relation_lineage: None,
                name_birth: None,
                kept_name: None,
            },
            PostureEventDraft::Replace {
                subject,
                source_lineage_id,
                target,
                target_lineage_id,
                kept_name,
            } => {
                let target_lineage_id = target_lineage_id
                    .or_else(|| created_lineages.get(&target).copied())
                    .or_else(|| match target {
                        LineageRecordTarget::Entity(entity_id) => entity_lineage(staged, entity_id),
                        LineageRecordTarget::Relation(_) => None,
                    })
                    .ok_or_else(|| {
                        "lineage replacement target lost its planned lineage".to_owned()
                    })?;
                AssignedPostureEvent {
                    kind: LineageEventKind::Replace,
                    decision_kind: LineageDecisionKind::ReplaceAccepted,
                    subject,
                    sources: vec![source_lineage_id],
                    targets: vec![target_lineage_id],
                    entity_node: None,
                    relation_lineage: None,
                    name_birth: None,
                    kept_name,
                }
            }
            PostureEventDraft::Split {
                subject,
                parent_lineage,
                adopted_parent,
                children,
            } => {
                let mut target_lineages = Vec::with_capacity(children.len());
                for child in children {
                    let child_lineage = created_lineages
                        .get(&child)
                        .copied()
                        .ok_or_else(|| "split child lost its planned lineage".to_owned())?;
                    target_lineages.push(child_lineage);
                }
                target_lineages.sort_unstable();
                AssignedPostureEvent {
                    kind: LineageEventKind::Split,
                    decision_kind: LineageDecisionKind::SplitAccepted,
                    subject,
                    sources: vec![parent_lineage],
                    targets: target_lineages,
                    entity_node: None,
                    relation_lineage: None,
                    name_birth: None,
                    kept_name: adopted_parent,
                }
            }
            PostureEventDraft::Merge {
                subject,
                source_lineages,
                target,
            } => {
                let (target_lineage, kept_name) = match target {
                    ValidatedMergeTarget::InPlaceKeeper {
                        lineage_id,
                        kept_name,
                    } => (lineage_id, Some(kept_name)),
                    ValidatedMergeTarget::RecreatedKeeper { target, kept_name } => {
                        let id = created_lineages.get(&target).copied().ok_or_else(|| {
                            "merge keeper target lost its planned lineage".to_owned()
                        })?;
                        (id, Some(kept_name))
                    }
                    ValidatedMergeTarget::MintedNew { target } => {
                        let id = created_lineages.get(&target).copied().ok_or_else(|| {
                            "merge minted target lost its planned lineage".to_owned()
                        })?;
                        (id, None)
                    }
                };
                AssignedPostureEvent {
                    kind: LineageEventKind::Merge,
                    decision_kind: LineageDecisionKind::MergeAccepted,
                    subject,
                    sources: source_lineages,
                    targets: vec![target_lineage],
                    entity_node: None,
                    relation_lineage: None,
                    name_birth: None,
                    kept_name,
                }
            }
        };
        assigned.push(item);
    }

    if reserved.next().is_some() {
        return Err("lineage id reservation exceeded posture plan".to_owned());
    }
    Ok(assigned)
}
