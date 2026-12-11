//! The cold half of what one branch keeps for each node: its output and the
//! reads of its last evaluation, beside gate and lifecycle metadata. The
//! hot half, change stamps and scheduling state, lives in
//! [`Hot`](super::hot::Hot). What the node is lives in the schema.

use std::sync::Arc;

use crate::graph::dependency::Dep;
use crate::time::{TemporalState, Tick};

/// Cloning a slot never copies its reads: a fork shares them until either
/// branch evaluates the node again, and an unshared branch replaces them in
/// place.
#[derive(Clone)]
pub(crate) struct Slot<K, V> {
    pub(crate) value: Option<V>,
    /// The output tolerant readers last saw change, for tolerance checks.
    pub(crate) anchor: Option<V>,
    /// The reads of the last evaluation, in read order.
    pub(crate) deps: Arc<Vec<Dep<K>>>,
    /// The node has computed and keeps that output: early cutoff compares
    /// against it.
    pub(crate) evaluated: bool,
    /// A closed `When` gate is holding back a change.
    pub(crate) held: bool,
    /// The next evaluation must recompute whatever its reads' stamps say:
    /// what it read changed without a stamp it could see moving (a key
    /// taken over by a producer, an upstream changed again at the revision
    /// it last changed at). Only a dirty node carries it.
    pub(crate) recompute: bool,
    pub(crate) timing: TemporalState,
    pub(crate) wake: Option<Tick>,
    /// How many times this slot was vacated by a removal.
    pub(crate) generation: u32,
    /// A removal vacated the slot and no node has taken it since.
    pub(crate) vacated: bool,
}

impl<K, V> Slot<K, V> {
    /// An input set to `value`, or a derived node not evaluated yet.
    pub(crate) fn new(value: Option<V>, input: bool) -> Self {
        Self {
            evaluated: input,
            value,
            anchor: None,
            deps: Arc::new(Vec::new()),
            held: false,
            recompute: false,
            timing: TemporalState::default(),
            wake: None,
            generation: 0,
            vacated: false,
        }
    }
}
