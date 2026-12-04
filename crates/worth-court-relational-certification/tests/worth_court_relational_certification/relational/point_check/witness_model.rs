//! The forward witness walk, written over the generated graph alone: the
//! independent oracle the point-check equivalence courts judge against.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use worth_relational::facade::authorization::{
    RelationalAuthorizationTraversalDirection as Direction,
    RelationalAuthorizationTraversalMode as Mode,
};
use worth_relational::facade::identity::EntityId;

use super::equivalence::Case;

/// The forward witness walk, written over the generated graph alone.
pub(super) fn model_witness(
    case: &Case,
    entities: &[EntityId],
    live: &[(EntityId, EntityId)],
    names: &BTreeMap<EntityId, String>,
    principal: EntityId,
    scope: EntityId,
) -> Option<Vec<EntityId>> {
    let neighbours = |entity: EntityId, direction: Direction| -> BTreeSet<EntityId> {
        live.iter()
            .filter_map(|(source, target)| match direction {
                Direction::Forward if *source == entity => Some(*target),
                Direction::Reverse if *target == entity => Some(*source),
                _ => None,
            })
            .collect()
    };
    let inverse = |direction: Direction| match direction {
        Direction::Forward => Direction::Reverse,
        Direction::Reverse => Direction::Forward,
    };
    let keep = |ordinal: usize, frontier: &mut BTreeSet<Vec<EntityId>>| {
        if let Some((at, entity)) = case.predicate {
            if at == ordinal {
                let expected = &names[&entities[entity]];
                // Outsiders carry their own names, never a node name.
                frontier.retain(|witness| names.get(witness.last().unwrap()) == Some(expected));
            }
        }
    };
    let mut frontier = BTreeSet::from([vec![principal]]);
    keep(0, &mut frontier);
    for (index, step) in case.steps.iter().enumerate() {
        let mut next = BTreeSet::new();
        match step.mode {
            Mode::Single => {
                for witness in &frontier {
                    for entity in neighbours(*witness.last().unwrap(), step.direction) {
                        next.insert([witness.clone(), vec![entity]].concat());
                    }
                }
            }
            Mode::Transitive {
                include_self,
                max_depth,
            } => {
                for witness in &frontier {
                    let start = *witness.last().unwrap();
                    let mut emitted = BTreeSet::new();
                    if include_self {
                        emitted.insert(start);
                    }
                    let mut expanded = BTreeSet::from([start]);
                    let mut queue = VecDeque::from([(start, 0)]);
                    while let Some((current, depth)) = queue.pop_front() {
                        if depth >= max_depth {
                            continue;
                        }
                        for entity in neighbours(current, step.direction) {
                            emitted.insert(entity);
                            if depth + 1 < max_depth && expanded.insert(entity) {
                                queue.push_back((entity, depth + 1));
                            }
                        }
                    }
                    for entity in emitted {
                        next.insert([witness.clone(), vec![entity]].concat());
                    }
                }
            }
            Mode::All => {
                let mut reached: BTreeMap<EntityId, &Vec<EntityId>> = BTreeMap::new();
                for witness in &frontier {
                    reached.entry(*witness.last().unwrap()).or_insert(witness);
                }
                let candidates: BTreeSet<_> = reached
                    .keys()
                    .flat_map(|entity| neighbours(*entity, step.direction))
                    .collect();
                for candidate in candidates {
                    let predecessors = neighbours(candidate, inverse(step.direction));
                    if let Some(first) = predecessors.first() {
                        if predecessors
                            .iter()
                            .all(|entity| reached.contains_key(entity))
                        {
                            next.insert([reached[first].clone(), vec![candidate]].concat());
                        }
                    }
                }
            }
        }
        frontier = next;
        keep(index + 1, &mut frontier);
    }
    if let Some((_, node)) = case.pin {
        frontier.retain(|witness| *witness.last().unwrap() == entities[node]);
    }
    frontier
        .into_iter()
        .find(|witness| *witness.last().unwrap() == scope)
}
