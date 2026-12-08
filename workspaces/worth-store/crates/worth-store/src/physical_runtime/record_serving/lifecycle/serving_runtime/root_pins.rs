//! The serving runtime's durable root pin door and open-time restoration.
use worth_store_physical_format::DurablePhysicalRootManifest;

use super::ServingPhysicalRuntime;
use crate::physical_runtime::stability::durable_pins::PhysicalRootPins;
use crate::physical_runtime::{PhysicalReadProtectionDenial, PhysicalRecordReader};
use crate::pin_table::{RootPinDenial, RootPinDropPolicy, RootPinId};
use worth_store_ordered_journal::facade::OrderedJournalName;

impl ServingPhysicalRuntime {
    /// Borrows the home's durable root pins.
    pub fn root_pins(&self) -> Result<PhysicalRootPins<'_>, RootPinDenial> {
        let parts = self.admit_parts().map_err(RootPinDenial::Shutdown)?;
        if parts.work_runtime.health.requires_inspection() {
            return Err(RootPinDenial::StorageUnavailable);
        }
        Ok(PhysicalRootPins::new(self))
    }

    pub(in crate::physical_runtime) fn pin_current_root(
        &self,
        parent: Option<RootPinId>,
        policy: RootPinDropPolicy,
        payload: Vec<u8>,
    ) -> Result<(RootPinId, DurablePhysicalRootManifest), RootPinDenial> {
        let parts = self.admit_parts().map_err(RootPinDenial::Shutdown)?;
        parts.publication.pin_current_root(parent, policy, payload)
    }

    /// Writes every unpublished WAL-first commit to media before a durable pin
    /// entry names one of their roots: chain publication writes each root a
    /// live pin holds. A refused publication refuses the pin.
    pub(in crate::physical_runtime) fn publish_pinned_roots(&self) -> Result<(), RootPinDenial> {
        let parts = self.admit_parts().map_err(RootPinDenial::Shutdown)?;
        parts
            .publication
            .publish_committed_chain()
            .map(drop)
            .map_err(|_| RootPinDenial::StorageUnavailable)
    }

    /// A protected reader of a pinned, possibly displaced, root.
    pub(in crate::physical_runtime) fn pinned_root_reader(
        &self,
        root: DurablePhysicalRootManifest,
    ) -> Result<PhysicalRecordReader, PhysicalReadProtectionDenial> {
        let parts = self.read_parts()?;
        let lease = self.root_protection().capture(&root)?;
        Ok(self.reader_from_captured_root(
            &parts,
            std::sync::Arc::new(crate::physical_runtime::durability::CommittedRoot::on_media(root)),
            lease,
        ))
    }

    /// Replay the pin journal before this runtime is handed out. A Store
    /// whose registry declares no pin journal holds no durable pins.
    pub(in crate::physical_runtime) fn restore_root_pins(&self) {
        if !self.root_protection().pins().awaits_wal_replay() {
            self.restore_root_pins_with_replayed_roots(Vec::new());
        }
    }

    /// Restore against the selected roots and the pending WAL roots while the
    /// publication writer can still retain roots named by newly replayed pins.
    pub(in crate::physical_runtime) fn restore_root_pins_with_replayed_roots(
        &self,
        recovered: Vec<DurablePhysicalRootManifest>,
    ) {
        let parts = self
            .admit_parts()
            .expect("pin restoration precedes serving");
        let registry = self.root_protection();
        let pins = registry.pins();
        let mut prior = pins.take_staged();
        let name = OrderedJournalName::physical_root_pins();
        if !self.journal_registry.contains(name) {
            pins.install_restored(Default::default());
            #[cfg(any(test, feature = "certification-test-authority"))]
            crate::physical_runtime::barrier_trace::record_physical_barrier(
                crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::PinsRestored {
                    live_pins: 0,
                },
            );
            return;
        }
        prior.extend(recovered);
        let restored = self.ordered_journal(name).ok().and_then(|journal| {
            crate::physical_runtime::stability::durable_pins::restore::replay(
                &journal,
                prior,
                parts.publication.current_root(),
            )
            .ok()
        });
        match restored {
            Some(core) => {
                pins.install_restored(core);
                #[cfg(any(test, feature = "certification-test-authority"))]
                crate::physical_runtime::barrier_trace::record_physical_barrier(
                    crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::PinsRestored {
                        live_pins: pins.live_pins(),
                    },
                );
            }
            None => pins.mark_unrestored(),
        }
    }
}
