//! The exact dependencies one committed read observed, as the addresses a
//! commit's touches lower to. Recording happens where the native read happens,
//! so an absent answer or an empty range is a dependency like any other.
use super::super::super::application_attempt::WorthQueryApplicationAdjacencyDirection as Direction;
use super::super::super::component_selection::ComponentSelection;
use super::super::super::output_lineage::invalidation::{
    fact_key::FactPostingKey as Key, fact_keys, touch_keys,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
};

use worth_foundational::facade::{AspectFieldLocator, AspectKey, AspectValue};
use worth_query_declaration::facade::application_schema::RelationDirection;
use worth_relational::facade::{
    history::RelationalDescriptiveTouch,
    identity::{EntityId, KindId, RelationId},
    indexes::DerivedIndexId,
    storage::AuthoritativeFieldComparisonKey,
};

/// More addresses than this and the read is not worth tracking.
const MAXIMUM_ADDRESSES: usize = 1 << 16;

/// What one committed read depends on. A read no address can name leaves the
/// footprint untracked, and nothing is ever concluded from it.
pub struct ReadFootprintRecorder {
    addresses: RefCell<Option<BTreeSet<Key>>>,
    requires_index_row_touches: Cell<bool>,
}

impl Default for ReadFootprintRecorder {
    fn default() -> Self {
        Self {
            addresses: RefCell::new(Some(BTreeSet::new())),
            requires_index_row_touches: Cell::new(false),
        }
    }
}

impl ReadFootprintRecorder {
    /// Some answer depended on more than addresses can say.
    pub fn untracked(&self) {
        *self.addresses.borrow_mut() = None;
    }

    /// Complexity: O(log addresses).
    fn record(&self, key: Key) {
        let mut addresses = self.addresses.borrow_mut();
        let Some(tracked) = addresses.as_mut() else {
            return;
        };
        tracked.insert(key);
        if tracked.len() > MAXIMUM_ADDRESSES {
            *addresses = None;
        }
    }

    pub fn entity(&self, entity: EntityId) {
        self.record(Key::EntityLifecycle(entity));
    }

    /// The exact target whose aggregate and refusal state were read.
    pub fn incoming_aggregate(&self, kind: KindId, index: DerivedIndexId, target: EntityId) {
        self.adjacency(target, kind, Direction::Incoming);
        self.record(Key::IndexDefinition(index));
        self.record(Key::AggregateTarget(index, target));
        self.requires_index_row_touches.set(true);
    }

    /// One root's range of a maintained reachability closure, whatever it
    /// held. Closure maintenance posts the ranges each commit changed.
    pub(crate) fn reachability_row(
        &self,
        index: DerivedIndexId,
        root: EntityId,
        direction: worth_relational::facade::indexes::ReachabilityDirection,
    ) {
        self.record(Key::IndexDefinition(index));
        self.record(Key::ReachabilityRow(index, root, direction));
        self.requires_index_row_touches.set(true);
    }

    pub fn relation(&self, relation: RelationId) {
        self.record(Key::RelationLifecycle(relation));
    }

    pub fn aspect(&self, entity: EntityId, aspect: &AspectKey) {
        self.entity(entity);
        self.record(Key::AspectRevision {
            entity,
            aspect: aspect.clone(),
        });
    }

    pub fn field(&self, entity: EntityId, locator: &AspectFieldLocator) {
        self.entity(entity);
        self.record(Key::FieldRevision {
            entity,
            aspect: locator.aspect().aspect_key().clone(),
            path: locator.field_path().clone(),
        });
    }

    /// The whole range, whatever it held.
    pub fn adjacency(&self, anchor: EntityId, kind: KindId, direction: Direction) {
        self.entity(anchor);
        self.record(Key::Adjacency {
            kind,
            anchor,
            direction,
        });
    }

    pub fn relation_field(
        &self,
        relation: RelationId,
        (from, to): (EntityId, EntityId),
        locator: &AspectFieldLocator,
    ) {
        self.entity(from);
        self.entity(to);
        self.record(Key::RelationLifecycle(relation));
        self.record(Key::RelationFieldRevision {
            relation,
            aspect: locator.aspect().aspect_key().clone(),
            path: locator.field_path().clone(),
        });
    }

    /// One probed equality key, matched or not.
    pub fn index_point(
        &self,
        index: DerivedIndexId,
        kind: KindId,
        locator: &AspectFieldLocator,
        value: &AspectValue,
    ) {
        self.record(Key::IndexDefinition(index));
        self.record(Key::IndexMembership {
            index,
            kind,
            aspect: locator.aspect().aspect_key().clone(),
            path: locator.field_path().clone(),
            key: AuthoritativeFieldComparisonKey::from_aspect_value(value),
        });
    }

    /// The component's coupling support and the path proving its visibility.
    ///
    /// Complexity: O(physical support) addresses.
    pub fn component(&self, selection: &ComponentSelection) {
        let visited = selection.visit_physical(|fact| {
            fact_keys::visit(&fact, |key| {
                self.record(key);
                Ok::<_, std::convert::Infallible>(())
            })
        });
        if visited.is_err() {
            self.untracked();
            return;
        }
        for source in selection.facts() {
            if let Some(walks) = &source.walks {
                for walk in walks.values() {
                    let key = walk.key();
                    for visit in walk.native().visits() {
                        self.adjacency(
                            visit.entity.entity_id,
                            key.relation_kind(),
                            direction(key.direction()),
                        );
                    }
                }
            }
            if let Some(derived) = &source.derived {
                for observation in derived.values() {
                    let data = observation.native().data();
                    for &(entity, _) in data.entity_dependencies() {
                        self.entity(entity);
                    }
                    for probe in data.adjacency_dependencies() {
                        let direction = if probe.outgoing {
                            Direction::Outgoing
                        } else {
                            Direction::Incoming
                        };
                        self.adjacency(probe.anchor, probe.relation, direction);
                    }
                }
            }
        }
    }

    /// The finished footprint, or `None` when the read was not tracked.
    pub fn finish(self) -> Option<CapturedReadFootprint> {
        self.addresses
            .into_inner()
            .map(|addresses| CapturedReadFootprint {
                addresses: addresses.into_iter().collect(),
                requires_index_row_touches: self.requires_index_row_touches.into_inner(),
            })
    }
}

pub fn direction(relation: RelationDirection) -> Direction {
    match relation {
        RelationDirection::Forward => Direction::Outgoing,
        RelationDirection::Reverse => Direction::Incoming,
    }
}

/// The addresses one committed read depended on.
pub struct CapturedReadFootprint {
    addresses: Box<[Key]>,
    requires_index_row_touches: bool,
}

impl CapturedReadFootprint {
    pub(crate) fn retained_address_bytes(&self) -> usize {
        self.addresses.iter().fold(
            worth_foundational::allocation_layout::vec_bytes::<Key>(self.addresses.len())
                .expect("live address layout"),
            |bytes, key| bytes.saturating_add(key.owned_retained_bytes()),
        )
    }

    pub(in crate::domain_computation::primary_graph) fn addresses(&self) -> &[Key] {
        &self.addresses
    }

    pub(crate) fn requires_index_row_touches(&self) -> bool {
        self.requires_index_row_touches
    }

    /// Whether one committed change can move what the read observed.
    ///
    /// Complexity: O(log addresses) for each address the touch lowers to.
    pub fn intersects(&self, touch: &RelationalDescriptiveTouch) -> bool {
        touch_keys::visit(touch, |key| {
            if self.addresses.binary_search(&key).is_ok() {
                Err(())
            } else {
                Ok(())
            }
        })
        .is_err()
    }
}
