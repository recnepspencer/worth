//! The root generations live durable pins hold, as a durable lineage index.
//!
//! A pin holds its root while `Active` or `Expiring`. A transition on one
//! pin can also complete an expiring ancestor whose last child or loan just
//! went, so each transition settles the pin and its ancestor chain: a
//! generation is released the moment its last live pin expires.

use std::collections::HashMap;

use super::PinnedPhysicalRoot;
use crate::physical_runtime::durability::DurableLineageLiveness;
use crate::pin_table::{RootPinCore, RootPinId, RootPinState};

#[derive(Default)]
pub(super) struct PinnedLineage {
    pub(super) generations: DurableLineageLiveness,
    held: HashMap<RootPinId, u64>,
}

impl PinnedLineage {
    /// The lineage of a restored table: one hold per live pin.
    pub(super) fn of(core: &RootPinCore<PinnedPhysicalRoot>) -> Self {
        let mut lineage = Self::default();
        for pin in core.live_pin_ids() {
            lineage.settle_one(core, pin);
        }
        lineage
    }

    /// Settles `pin` and every ancestor after one transition on `pin`.
    pub(super) fn settle(&mut self, core: &RootPinCore<PinnedPhysicalRoot>, pin: RootPinId) {
        let mut next = Some(pin);
        while let Some(pin) = next {
            next = core.parent(pin);
            self.settle_one(core, pin);
        }
    }

    fn settle_one(&mut self, core: &RootPinCore<PinnedPhysicalRoot>, pin: RootPinId) {
        let live = core
            .state(pin)
            .is_some_and(|state| state != RootPinState::Expired);
        if live && !self.held.contains_key(&pin) {
            if let Some(root) = core.root(pin) {
                self.held.insert(pin, root);
                self.generations.hold(root);
            }
        } else if !live && let Some(root) = self.held.remove(&pin) {
            self.generations.release(root);
        }
    }
}
