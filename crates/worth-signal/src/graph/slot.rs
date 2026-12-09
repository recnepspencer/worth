//! What a graph keeps for each node.

use worth_id::Stamp;

use crate::graph::dependency::Dep;
use crate::graph::node::Derived;
use crate::time::{TemporalState, Tick};

#[derive(Clone)]
pub(crate) enum Kind<K, V> {
    Input,
    Derived(Derived<K, V>),
}

/// When a node's output last changed: exactly, and beyond its tolerance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ChangeStamps {
    pub(crate) exact: Stamp,
    pub(crate) tolerant: Stamp,
}

#[derive(Clone)]
pub(crate) struct Slot<K, V> {
    pub(crate) kind: Kind<K, V>,
    pub(crate) value: Option<V>,
    pub(crate) stamps: ChangeStamps,
    /// The output tolerant readers last saw change, for tolerance checks.
    pub(crate) anchor: Option<V>,
    /// The reads of the last evaluation, in read order.
    pub(crate) deps: Vec<Dep<K>>,
    pub(crate) evaluated: bool,
    /// A closed `When` gate is holding back a change.
    pub(crate) held: bool,
    pub(crate) timing: TemporalState,
    pub(crate) wake: Option<Tick>,
}

impl<K, V> Slot<K, V> {
    pub(crate) fn new(kind: Kind<K, V>, value: Option<V>, stamp: Stamp) -> Self {
        Self {
            evaluated: matches!(kind, Kind::Input),
            kind,
            value,
            stamps: ChangeStamps {
                exact: stamp,
                tolerant: stamp,
            },
            anchor: None,
            deps: Vec::new(),
            held: false,
            timing: TemporalState::default(),
            wake: None,
        }
    }

    pub(crate) fn derived(&self) -> Option<&Derived<K, V>> {
        match &self.kind {
            Kind::Input => None,
            Kind::Derived(derived) => Some(derived),
        }
    }

    pub(crate) fn is_eager(&self) -> bool {
        self.derived()
            .is_some_and(|derived| derived.settlement == crate::graph::node::Settlement::Eager)
    }
}
