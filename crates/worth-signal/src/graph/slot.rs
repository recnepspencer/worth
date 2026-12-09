//! What one branch keeps for each node: its output, change stamps and the
//! reads of its last evaluation. What the node is lives in the schema.

use std::sync::Arc;

use worth_id::Stamp;

use crate::graph::dependency::Dep;
use crate::time::{TemporalState, Tick};

/// When a node's output last changed: exactly, and beyond its tolerance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ChangeStamps {
    pub(crate) exact: Stamp,
    pub(crate) tolerant: Stamp,
}

/// Cloning a slot never copies its reads: a fork shares them until either
/// branch evaluates the node again, and an unshared branch replaces them in
/// place.
#[derive(Clone)]
pub(crate) struct Slot<K, V> {
    pub(crate) value: Option<V>,
    pub(crate) stamps: ChangeStamps,
    /// The output tolerant readers last saw change, for tolerance checks.
    pub(crate) anchor: Option<V>,
    /// The reads of the last evaluation, in read order.
    pub(crate) deps: Arc<Vec<Dep<K>>>,
    pub(crate) evaluated: bool,
    /// A closed `When` gate is holding back a change.
    pub(crate) held: bool,
    pub(crate) timing: TemporalState,
    pub(crate) wake: Option<Tick>,
    /// How many times this slot was vacated by a removal.
    pub(crate) generation: u32,
    /// A removal vacated the slot and no node has taken it since.
    pub(crate) vacated: bool,
}

impl<K, V> Slot<K, V> {
    /// An input set to `value`, or a derived node not evaluated yet.
    pub(crate) fn new(value: Option<V>, input: bool, stamp: Stamp) -> Self {
        Self {
            evaluated: input,
            value,
            stamps: ChangeStamps {
                exact: stamp,
                tolerant: stamp,
            },
            anchor: None,
            deps: Arc::new(Vec::new()),
            held: false,
            timing: TemporalState::default(),
            wake: None,
            generation: 0,
            vacated: false,
        }
    }
}
