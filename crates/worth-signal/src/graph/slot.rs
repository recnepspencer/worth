//! The cold half of what one branch keeps for each node: its output and the
//! reads of its last evaluation, beside gate and lifecycle metadata. The
//! hot half, change stamps and scheduling state, lives in
//! [`Hot`](super::hot::Hot). What the node is lives in the schema.

use super::recorded::Recorded;
use super::regions::Crossings;
use crate::time::{TemporalState, Tick};
use worth_ptree::RegionLaw;

/// Only tolerant, temporal and pending history nodes need this state. Keep it off the
/// pages copied when a branch updates ordinary formula outputs.
#[derive(Clone)]
pub(super) struct Gates<V> {
    pub(super) anchor: Option<V>,
    /// Last publication while history has no current output.
    pub(super) prior: Option<std::sync::Arc<V>>,
    pub(super) timing: TemporalState,
    pub(super) wake: Option<Tick>,
}

#[derive(Clone)]
pub(crate) struct Slot<K, V, G: RegionLaw> {
    pub(crate) value: Option<V>,
    gates: Option<Box<Gates<V>>>,
    /// The reads of the last evaluation, in read order.
    pub(super) deps: Recorded<K, G>,
    /// The evaluator has observed the current body, including a candidate
    /// whose publication is still waiting for time.
    pub(crate) evaluated: bool,
    /// A closed predicate or a held upstream limits this output to display.
    pub(crate) held: bool,
    /// The next evaluation must recompute whatever its reads' stamps say:
    /// what it read changed without a stamp it could see moving (a key
    /// taken over by a producer, an upstream changed again at the revision
    /// it last changed at). Only a dirty node carries it.
    pub(crate) recompute: bool,
    /// Which region crossings the output changed for, or is yet to.
    pub(super) crossings: Crossings<G>,
    /// How many times this slot was vacated by a removal.
    pub(crate) generation: u32,
    /// A removal vacated the slot and no node has taken it since.
    pub(crate) vacated: bool,
}

impl<K, V, G: RegionLaw> Slot<K, V, G> {
    pub(super) fn gates(&mut self) -> &mut Gates<V> {
        self.gates.get_or_insert_with(|| {
            Box::new(Gates {
                anchor: None,
                prior: None,
                timing: TemporalState::default(),
                wake: None,
            })
        })
    }

    pub(super) fn prior(&self) -> Option<&std::sync::Arc<V>> {
        self.gates.as_ref()?.prior.as_ref()
    }

    /// Only a new publication replaces history. While a read is pending
    /// retain the prior value separately from the visible output.
    pub(super) fn update_history(&mut self, publishing: bool)
    where
        V: Clone,
    {
        if publishing {
            if let Some(gates) = self.gates.as_mut() {
                gates.prior = None;
            }
        } else if let Some(last) = self.value.clone() {
            self.gates().prior = Some(std::sync::Arc::new(last));
        }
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
            crossings: None,
            generation: 0,
            vacated: false,
        }
    }
}
