//! Which touched workflow records decide together.
use std::collections::{BTreeMap, BTreeSet};

use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_relational::facade::runtime::RelationalAdjacencyDirection as Direction;

use super::view::WorkflowView;
use super::WorkflowMergeDenial as Denial;

use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

/// One workflow record some side touched, as a side that holds it does.
#[derive(Clone, Copy, Debug)]
pub enum WorkflowTouch {
    Entity {
        entity: EntityId,
        kind: KindId,
    },
    Relation {
        relation: RelationId,
        kind: KindId,
        from: EntityId,
        to: EntityId,
    },
}

/// Records one decision covers.
#[derive(Clone, Debug, Default)]
pub struct WorkflowScope {
    /// The instances among them. A scope with none is a lineage's definitions.
    pub instances: BTreeSet<EntityId>,
    /// The lineages whose definitions are among them.
    pub lineages: BTreeSet<EntityId>,
    pub entities: BTreeSet<EntityId>,
    pub relations: BTreeSet<RelationId>,
}

/// Put every touched record with the instances or the lineage it belongs to.
///
/// Every record the engine writes joins what it belongs to in the commit that
/// writes it. Instances one continues the other by are one scope.
///
/// Complexity: O(touches * log(touches)).
pub fn group_touches(
    layout: &WorthQueryWorkflowLayout,
    touches: &[WorkflowTouch],
) -> Vec<WorkflowScope> {
    let mut joined = Joined::default();
    for touch in touches {
        if let WorkflowTouch::Relation { kind, from, to, .. } = *touch
            && stays_in_scope(layout, kind)
        {
            joined.join(from, to);
        }
    }
    let mut scopes: BTreeMap<EntityId, WorkflowScope> = BTreeMap::new();
    for touch in touches {
        let anchor = match *touch {
            WorkflowTouch::Entity { entity, .. } => entity,
            WorkflowTouch::Relation { from, .. } => from,
        };
        let scope = scopes.entry(joined.root(anchor)).or_default();
        scope.note(layout, *touch);
    }
    scopes.into_values().collect()
}

/// Name the lineage of every scope that changes a definition and nothing else, as
/// adopting a program does.
pub fn complete_scopes(
    layout: &WorthQueryWorkflowLayout,
    views: &[&WorkflowView<'_>],
    mut scopes: Vec<WorkflowScope>,
) -> Result<Vec<WorkflowScope>, Denial> {
    for scope in &mut scopes {
        if !scope.instances.is_empty() || !scope.lineages.is_empty() {
            continue;
        }
        for view in views {
            for entity in &scope.entities {
                let kind = layout.lineage_definition_relation;
                let owners = view.edges(*entity, kind, Direction::Incoming)?;
                let owners = owners.into_iter().map(|edge| edge.other);
                scope.lineages.extend(owners);
            }
        }
        // A record of no workflow is nobody's to decide.
        if scope.lineages.is_empty() {
            return Err(Denial::RecordUnreadable);
        }
    }
    Ok(scopes)
}

/// Whether both ends of a relation belong to one scope. A relation that does not
/// leads to what several instances share: a lineage, a definition, a node, or a
/// record of the application.
fn stays_in_scope(layout: &WorthQueryWorkflowLayout, kind: KindId) -> bool {
    let leaves = [
        layout.instance_lineage_relation,
        layout.live_instance_lineage_relation,
        layout.instance_definition_relation,
        layout.instance_subject_relation,
        layout.transition_node_relation,
        layout.captured_input.resource,
        layout.operation_output.target,
    ];
    !leaves.contains(&kind)
}

impl WorkflowScope {
    /// An instance or a lineage the scope is called by.
    pub fn named_by(&self) -> Option<EntityId> {
        self.instances.first().or(self.lineages.first()).copied()
    }

    fn note(&mut self, layout: &WorthQueryWorkflowLayout, touch: WorkflowTouch) {
        let from_instance = [
            layout.instance_lineage_relation,
            layout.live_instance_lineage_relation,
            layout.instance_definition_relation,
            layout.instance_subject_relation,
            layout.instance_transition_relation,
            layout.instance_prior_effect_relation,
        ];
        let between_instances = [
            layout.instance_migrated_from_relation,
            layout.instance_succeeded_from_relation,
        ];
        let from_lineage = [
            layout.current_definition_relation,
            layout.lineage_definition_relation,
        ];
        match touch {
            WorkflowTouch::Entity { entity, kind } => {
                self.entities.insert(entity);
                if kind == layout.instance.entity_kind {
                    self.instances.insert(entity);
                } else if kind == layout.lineage.entity_kind {
                    self.lineages.insert(entity);
                }
            }
            WorkflowTouch::Relation {
                relation,
                kind,
                from,
                to,
            } => {
                self.relations.insert(relation);
                if from_instance.contains(&kind) {
                    self.instances.insert(from);
                } else if between_instances.contains(&kind) {
                    self.instances.extend([from, to]);
                } else if from_lineage.contains(&kind) {
                    self.lineages.insert(from);
                }
            }
        }
    }
}

/// Which records are joined, by the first of each group.
#[derive(Default)]
struct Joined(BTreeMap<EntityId, EntityId>);

impl Joined {
    fn root(&self, id: EntityId) -> EntityId {
        let mut root = id;
        while let Some(parent) = self.0.get(&root) {
            root = *parent;
        }
        root
    }

    fn join(&mut self, one: EntityId, other: EntityId) {
        let (one, other) = (self.root(one), self.root(other));
        if one != other {
            self.0.insert(one.max(other), one.min(other));
        }
    }
}
