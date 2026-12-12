//! The cold half of what one branch keeps for each node: its output and the
//! reads of its last evaluation, beside gate and lifecycle metadata. The
//! hot half, change stamps and scheduling state, lives in
//! [`Hot`](super::hot::Hot). What the node is lives in the schema.

use super::recorded::Recorded;
use crate::time::{TemporalState, Tick};

/// Only tolerant and temporal nodes need this state. Keep it off the
/// pages copied when a branch updates ordinary formula outputs.
#[derive(Clone)]
pub(super) struct Gates<V> {
    pub(super) anchor: Option<V>,
    pub(super) timing: TemporalState,
    pub(super) wake: Option<Tick>,
}

#[derive(Clone)]
pub(crate) struct Slot<K, V> {
    pub(crate) value: Option<V>,
    gates: Option<Box<Gates<V>>>,
    /// The reads of the last evaluation, in read order.
    pub(super) deps: Recorded<K>,
    /// The node has computed and keeps that output: early cutoff compares
    /// against it.
    pub(crate) evaluated: bool,
    /// A closed `when` gate is holding back a change.
    pub(crate) held: bool,
    /// The next evaluation must recompute whatever its reads' stamps say:
    /// what it read changed without a stamp it could see moving (a key
    /// taken over by a producer, an upstream changed again at the revision
    /// it last changed at). Only a dirty node carries it.
    pub(crate) recompute: bool,
    /// How many times this slot was vacated by a removal.
    pub(crate) generation: u32,
    /// A removal vacated the slot and no node has taken it since.
    pub(crate) vacated: bool,
}

impl<K, V> Slot<K, V> {
    pub(super) fn gates(&mut self) -> &mut Gates<V> {
        self.gates.get_or_insert_with(|| {
            Box::new(Gates {
                anchor: None,
                timing: TemporalState::default(),
                wake: None,
            })
        })
    }

    pub(super) fn anchor(&self) -> Option<&V> {
        self.gates.as_ref()?.anchor.as_ref()
    }

    pub(super) fn wake(&self) -> Option<Tick> {
        self.gates.as_ref()?.wake
    }

    /// Ordinary formulas may display a held output. A new request,
    /// produced key or serving read needs a current publication.
    pub(super) fn withheld(&self) -> bool {
        self.held || self.timing().pending_since().is_some()
    }

    pub(super) fn timing(&self) -> TemporalState {
        self.gates.as_ref().map(|g| g.timing).unwrap_or_default()
    }

    /// An input set to `value`, or a derived node not evaluated yet.
    pub(crate) fn new(value: Option<V>, input: bool) -> Self {
        Self {
            evaluated: input,
            value,
            gates: None,
            deps: Vec::new().into(),
            held: false,
            recompute: false,
            generation: 0,
            vacated: false,
        }
    }
}
