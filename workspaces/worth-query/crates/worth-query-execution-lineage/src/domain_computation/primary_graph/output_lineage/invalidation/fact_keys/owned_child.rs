//! Physical addresses that may change one owned-child selection.
use super::*;

pub(super) fn owned_child<E, F>(
    observation: &crate::domain_computation::primary_graph::application_attempt::fact::owned_child::OwnedChildObservation,
    projection: &mut Projection<F>,
) -> Result<(), FactKeyProjectionStop<E>>
where
    F: FnMut(Key) -> Result<(), E>,
{
    let point = observation.point();
    projection.key(|| Key::IndexDefinition(point.index))?;
    projection.key(|| Key::EntityLifecycle(point.owner))?;
    projection.key(|| Key::Adjacency {
        kind: point.relation_kind,
        anchor: point.owner,
        direction: Direction::Incoming,
    })?;
    let (aspect, path) = locator_parts(&point.locator);
    projection.key(|| Key::IndexMembership {
        index: point.key_index,
        kind: point.child_kind,
        aspect: aspect.clone(),
        path: path.clone(),
        key: AuthoritativeFieldComparisonKey::from_aspect_value(&point.key),
    })?;
    if let Some(child) = observation.child() {
        projection.key(|| Key::EntityLifecycle(child))?;
    }
    Ok(())
}
