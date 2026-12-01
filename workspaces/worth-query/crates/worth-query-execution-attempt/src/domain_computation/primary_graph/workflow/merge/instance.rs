//! One instance: what it is about, whether it runs, and its history.
use std::collections::{BTreeMap, BTreeSet};

use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalAdjacencyDirection as Direction;

use super::view::{WorkflowEdge, WorkflowFields, WorkflowView};
use super::WorkflowMergeDenial as Denial;
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

/// What an instance is called.
#[derive(Clone, Debug)]
pub struct WorkflowInstanceNames {
    pub lineage: EntityId,
    /// The identity its definitions were published under.
    pub workflow: Option<String>,
    pub subject: Option<EntityId>,
}

/// Everything an instance's history is, apart from where it runs. Its facts are
/// immutable, so which of them there are is all there is to compare.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowInstanceHistory {
    fields: WorkflowFields,
    edges: Vec<Vec<WorkflowEdge>>,
}

/// One transition of an instance, as far as a merge reads it.
pub(super) struct WorkflowTransitionFacts {
    pub(super) entity: EntityId,
    pub(super) occurrence: u64,
    pub(super) node: EntityId,
    pub(super) receipted: bool,
    pub(super) evidence: Option<EntityId>,
    pub(super) approval: Option<EntityId>,
}

/// The last run of each node.
pub(super) fn latest_of_each_node(
    transitions: &[WorkflowTransitionFacts],
) -> BTreeMap<EntityId, &WorkflowTransitionFacts> {
    let mut latest: BTreeMap<EntityId, &WorkflowTransitionFacts> = BTreeMap::new();
    for transition in transitions {
        let held = latest.entry(transition.node).or_insert(transition);
        if transition.occurrence > held.occurrence {
            *held = transition;
        }
    }
    latest
}

/// Reads instances of one layout at one commit.
#[derive(Clone, Copy)]
pub struct WorkflowInstances<'v, 'a> {
    pub layout: &'v WorthQueryWorkflowLayout,
    pub view: &'v WorkflowView<'a>,
}

impl WorkflowInstances<'_, '_> {
    /// `None` where the commit does not hold the instance.
    ///
    /// Complexity: O(the instance's transitions).
    pub fn history(&self, id: EntityId) -> Result<Option<WorkflowInstanceHistory>, Denial> {
        let layout = self.layout;
        let Some((_, mut fields)) = self.view.entity(id)? else {
            return Ok(None);
        };
        // Where an instance runs is no part of what it did.
        let home = &layout.instance.branch_occurrence;
        fields.retain(|(aspect, field), _| {
            let named = field.as_slice();
            aspect != home.aspect().aspect_key() || named != home.field_path().fields()
        });
        let read = |kind, direction| self.view.edges(id, kind, direction);
        Ok(Some(WorkflowInstanceHistory {
            fields,
            edges: vec![
                read(layout.instance_lineage_relation, Direction::Outgoing)?,
                read(layout.live_instance_lineage_relation, Direction::Outgoing)?,
                read(layout.instance_definition_relation, Direction::Outgoing)?,
                read(layout.instance_subject_relation, Direction::Outgoing)?,
                read(layout.instance_transition_relation, Direction::Outgoing)?,
                read(layout.instance_prior_effect_relation, Direction::Outgoing)?,
                read(layout.instance_migrated_from_relation, Direction::Outgoing)?,
                read(layout.instance_migrated_from_relation, Direction::Incoming)?,
                read(layout.instance_succeeded_from_relation, Direction::Outgoing)?,
                read(layout.instance_succeeded_from_relation, Direction::Incoming)?,
            ],
        }))
    }

    /// Whether the instance holds its place in its lineage.
    pub fn live(&self, id: EntityId) -> Result<bool, Denial> {
        let memberships = self.view.edges(
            id,
            self.layout.live_instance_lineage_relation,
            Direction::Outgoing,
        )?;
        Ok(!memberships.is_empty())
    }

    /// Every instance that holds a place in the lineage.
    ///
    /// Complexity: O(live instances of the lineage), which its ceiling bounds.
    pub(super) fn live_in(&self, lineage: EntityId) -> Result<BTreeSet<EntityId>, Denial> {
        let kind = self.layout.live_instance_lineage_relation;
        let edges = self.view.edges(lineage, kind, Direction::Incoming)?;
        Ok(edges.into_iter().map(|edge| edge.other).collect())
    }

    pub fn lineage(&self, id: EntityId) -> Result<Option<EntityId>, Denial> {
        self.view.only(id, self.layout.instance_lineage_relation)
    }

    /// The record the instance is about: the one it was born with, or the one its
    /// start named.
    pub fn subject(&self, id: EntityId) -> Result<Option<EntityId>, Denial> {
        let born = self.view.only(id, self.layout.instance_subject_relation)?;
        match born {
            Some(subject) => Ok(Some(subject)),
            None => self.view.named(
                id,
                [
                    &self.layout.instance.subject_partition,
                    &self.layout.instance.subject_slot,
                    &self.layout.instance.subject_generation,
                ],
            ),
        }
    }

    /// The names of an instance, or of a lineage.
    pub fn names(&self, id: EntityId) -> Result<Option<WorkflowInstanceNames>, Denial> {
        let Some((kind, _)) = self.view.entity(id)? else {
            return Ok(None);
        };
        if kind == self.layout.lineage.entity_kind {
            return Ok(Some(WorkflowInstanceNames {
                lineage: id,
                workflow: self.view.text(id, &self.layout.lineage.identity)?,
                subject: None,
            }));
        }
        let Some(lineage) = self.lineage(id)? else {
            return Ok(None);
        };
        Ok(Some(WorkflowInstanceNames {
            lineage,
            workflow: self.view.text(lineage, &self.layout.lineage.identity)?,
            subject: self.subject(id)?,
        }))
    }

    /// Complexity: O(the instance's transitions).
    pub(super) fn transitions(&self, id: EntityId) -> Result<Vec<WorkflowTransitionFacts>, Denial> {
        let layout = self.layout;
        let kind = layout.instance_transition_relation;
        let edges = self.view.edges(id, kind, Direction::Outgoing)?;
        let read = |edge: &WorkflowEdge| {
            let entity = edge.other;
            let view = self.view;
            let occurrence = view.u64(entity, &layout.transition.occurrence)?;
            let node = view.only(entity, layout.transition_node_relation)?;
            let receipt = &layout.transition.operation_receipt_identity;
            Ok(WorkflowTransitionFacts {
                entity,
                occurrence: occurrence.ok_or(Denial::RecordUnreadable)?,
                node: node.ok_or(Denial::RecordUnreadable)?,
                receipted: view.field(entity, receipt)?.is_some(),
                evidence: view.only(entity, layout.transition_assessment_evidence_relation)?,
                approval: view.only(entity, layout.transition_approval_relation)?,
            })
        };
        edges.iter().map(read).collect()
    }

    /// Whether an approval waits for its operation: it approves, and the operation
    /// has not run since it was decided.
    pub(super) fn outstanding(
        &self,
        approval: EntityId,
        decided: &WorkflowTransitionFacts,
        transitions: &[WorkflowTransitionFacts],
    ) -> Result<bool, Denial> {
        let fields = &self.layout.approval;
        if self.view.text(approval, &fields.decision)?.as_deref() != Some("approve") {
            return Ok(false);
        }
        let target = self.view.text(approval, &fields.target_operation)?;
        for later in transitions {
            if later.receipted
                && later.occurrence > decided.occurrence
                && self.view.text(later.node, &self.layout.node.member)? == target
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether some approval of the instance waits for its operation.
    ///
    /// Complexity: O(the instance's transitions).
    pub(super) fn approval_unperformed(&self, id: EntityId) -> Result<bool, Denial> {
        let transitions = self.transitions(id)?;
        for decided in latest_of_each_node(&transitions).values() {
            if let Some(approval) = decided.approval
                && self.outstanding(approval, decided, &transitions)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether an operation of the instance is out with its owner.
    pub(super) fn operation_unsettled(&self, id: EntityId) -> Result<bool, Denial> {
        let held = self.view.field(id, &self.layout.instance.owner_custody)?;
        let Some(held) = held else {
            return Ok(false);
        };
        for transition in self.transitions(id)? {
            let identity = &self.layout.transition.identity;
            if self.view.field(transition.entity, identity)?.as_ref() == Some(&held) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
