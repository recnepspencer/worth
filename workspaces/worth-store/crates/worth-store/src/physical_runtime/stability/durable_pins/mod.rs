//! Durable O(1) root pins on a serving Store (Store Milestone 4, Phase M4.1).
//!
//! `pin_current` selects the current root under the current-root lock and
//! reclaim fence, protects it in memory at once, and appends one constant-size
//! entry to the Store-owned `store.root-pins` journal: no record scan and no
//! copy of base state. Open replays that journal before the serving runtime is
//! handed out, so a pinned root and every ancestor a live child overlays stay
//! protected across displaced-segment retirement and crash/reopen, while
//! unrelated displaced garbage keeps retiring.
//!
//! A durable entry names only a root on media. Crash recovery redoes the
//! unpublished WAL-first commits into one root, so a root that only those
//! commits reached would not survive an abort: `pin_current` publishes the
//! committed chain, which writes every pinned root, before its entry.
//! A successor pin travels in the mutation's WAL member. Its admission
//! publishes the predecessor chain first and requires the successor root
//! to reach media before acknowledging the mutation and pin.
//!
//! Ordering keeps protection conservative across any crash: a pin takes effect
//! in memory before its durable entry, while `Expiring` and `Expired` steps
//! are written durably before memory advances (`Expiring` is also applied
//! conservatively in memory if its append fate is indeterminate, and left
//! unchanged on proven `NoEffect`).
pub(in crate::physical_runtime) mod event;
mod loan;
mod request;
pub(in crate::physical_runtime) mod restore;
mod successor;

use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, OrderedJournalPublication, OrderedJournalPublicationFailure,
    PhysicalMutationDeadline, ServingPhysicalRuntime,
};
use crate::pin_table::{RootPinDenial, RootPinDropPolicy, RootPinExpiry, RootPinId, RootPinState};
use event::{RootPinEvent, MAXIMUM_PIN_PAYLOAD_BYTES};
pub use loan::PhysicalRootPinLoan;
pub use request::PhysicalRootPinRequestDenial;
pub(in crate::physical_runtime) use successor::SuccessorRootPin;
use worth_store_ordered_journal::facade::OrderedJournalName;

/// A durable pin and the root generation it protects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalRootPinReceipt {
    pin: RootPinId,
    root_generation: u64,
}

impl PhysicalRootPinReceipt {
    pub const fn pin(self) -> RootPinId {
        self.pin
    }
    pub const fn root_generation(self) -> u64 {
        self.root_generation
    }
}

/// Where and how long each durable pin entry may take.
#[derive(Debug, Clone, Copy)]
pub struct PhysicalRootPinWrite {
    pub placement: AdmittedRecordPlacementPolicy,
    pub deadline: PhysicalMutationDeadline,
}

/// Borrowed pin door of one serving Store.
pub struct PhysicalRootPins<'runtime> {
    serving: &'runtime ServingPhysicalRuntime,
}

enum AppendFate {
    NoEffect,
    Indeterminate,
}

impl<'runtime> PhysicalRootPins<'runtime> {
    pub(in crate::physical_runtime) const fn new(
        serving: &'runtime ServingPhysicalRuntime,
    ) -> Self {
        Self { serving }
    }

    /// Pin the current root, optionally overlaying `parent`.
    ///
    /// Cost: one constant-size journal append; independent of Store size.
    /// A pinned root that only WAL-first commits reached is first written to
    /// media with the unpublished committed chain, bounded by the checkpoint
    /// memory limit.
    pub fn pin_current(
        &self,
        parent: Option<RootPinId>,
        policy: RootPinDropPolicy,
        payload: Vec<u8>,
        write: PhysicalRootPinWrite,
    ) -> Result<PhysicalRootPinReceipt, RootPinDenial> {
        self.pin_current_with(parent, policy, payload, &mut |event| {
            self.append(event, write)
        })
    }

    fn pin_current_with(
        &self,
        parent: Option<RootPinId>,
        policy: RootPinDropPolicy,
        payload: Vec<u8>,
        append: &mut dyn FnMut(&RootPinEvent) -> Result<(), AppendFate>,
    ) -> Result<PhysicalRootPinReceipt, RootPinDenial> {
        if payload.len() > MAXIMUM_PIN_PAYLOAD_BYTES {
            return Err(RootPinDenial::PayloadTooLarge);
        }
        let registry = self.serving.root_protection();
        let pins = registry.pins();
        let _journal = pins.lock_journal();
        let (pin, root) = self
            .serving
            .pin_current_root(parent, policy, payload.clone())?;
        if let Err(denial) = self.serving.publish_pinned_roots() {
            pins.withdraw(pin);
            return Err(denial);
        }
        let event = RootPinEvent::Acquire {
            pin,
            root: root.generation(),
            policy,
            parent,
            inline_tail: crate::physical_runtime::stability::inline_tail_of(&root),
            payload,
        };
        match append(&event) {
            Ok(()) => {
                #[cfg(any(test, feature = "certification-test-authority"))]
                crate::physical_runtime::barrier_trace::record_physical_barrier(
                    crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::PinAcquired {
                        pin: pin.ordinal(),
                        parent: parent.map(RootPinId::ordinal),
                        root_generation: root.generation(),
                    },
                );
                Ok(PhysicalRootPinReceipt {
                    pin,
                    root_generation: root.generation(),
                })
            }
            Err(AppendFate::NoEffect) => {
                pins.withdraw(pin);
                Err(RootPinDenial::StorageUnavailable)
            }
            Err(AppendFate::Indeterminate) => Err(RootPinDenial::StorageIndeterminate),
        }
    }

    /// Admit one in-process reader loan; `Expiring` and `Expired` pins refuse.
    pub fn loan(&self, pin: RootPinId) -> Result<PhysicalRootPinLoan<'runtime>, RootPinDenial> {
        let _operation = self
            .serving
            .enter_serving_operation()
            .map_err(RootPinDenial::Shutdown)?;
        PhysicalRootPinLoan::admit(self.serving, pin)
    }

    /// Request expiry: `Active -> Expiring` now, then complete
    /// `Expiring -> Expired` for this pin and each ancestor once drained.
    pub fn expire(
        &self,
        pin: RootPinId,
        write: PhysicalRootPinWrite,
    ) -> Result<RootPinState, RootPinDenial> {
        self.expire_with(pin, &mut |event| self.append(event, write))
    }

    fn expire_with(
        &self,
        pin: RootPinId,
        append: &mut dyn FnMut(&RootPinEvent) -> Result<(), AppendFate>,
    ) -> Result<RootPinState, RootPinDenial> {
        let registry = self.serving.root_protection();
        let pins = registry.pins();
        let _journal = pins.lock_journal();
        if pins.expiry(pin)? == RootPinExpiry::BeginExpiring {
            match append(&RootPinEvent::Expiring { pin }) {
                Ok(()) => {
                    pins.expire(pin)?;
                    #[cfg(any(test, feature = "certification-test-authority"))]
                    crate::physical_runtime::barrier_trace::record_physical_barrier(
                        crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::PinExpiring {
                            pin: pin.ordinal(),
                        },
                    );
                }
                Err(AppendFate::Indeterminate) => {
                    let _ = pins.expire(pin);
                    return Err(RootPinDenial::StorageIndeterminate);
                }
                Err(AppendFate::NoEffect) => {
                    return Err(RootPinDenial::StorageUnavailable);
                }
            }
        }
        self.settle(pin, append)?;
        pins.state(pin).ok_or(RootPinDenial::PinNotFound)
    }

    /// Maintenance step: complete every drained `Expiring` pin and its drained
    /// `Expiring` ancestors. Returns how many pins reached `Expired`.
    pub fn settle_drained(&self, write: PhysicalRootPinWrite) -> Result<usize, RootPinDenial> {
        self.settle_drained_with(&mut |event| self.append(event, write))
    }

    fn settle_drained_with(
        &self,
        append: &mut dyn FnMut(&RootPinEvent) -> Result<(), AppendFate>,
    ) -> Result<usize, RootPinDenial> {
        let registry = self.serving.root_protection();
        let pins = registry.pins();
        let _journal = pins.lock_journal();
        let before = pins.live_pins();
        for pin in pins.drained()? {
            self.settle(pin, append)?;
        }
        Ok(before.saturating_sub(pins.live_pins()))
    }

    pub fn state(&self, pin: RootPinId) -> Option<RootPinState> {
        self.serving.root_protection().pins().state(pin)
    }

    pub fn root_generation(&self, pin: RootPinId) -> Option<u64> {
        self.serving.root_protection().pins().root(pin)
    }

    /// The owner bytes recorded with a pin that still protects its root.
    pub fn payload(&self, pin: RootPinId) -> Option<Vec<u8>> {
        self.serving.root_protection().pins().payload(pin)
    }

    /// The head position `journal` held in the pinned root itself, so every
    /// component coordinate names exactly the pinned frontier.
    pub fn pinned_journal_head(&self, pin: RootPinId, journal: OrderedJournalName) -> Option<u64> {
        self.serving
            .root_protection()
            .pins()
            .journal_head(pin, journal.anchor())
    }

    /// Pins that still protect a root.
    pub fn live_pins(&self) -> usize {
        self.serving.root_protection().pins().live_pins()
    }

    /// Pin identities that still protect a root (`Active` or `Expiring`),
    /// restored from the durable pin journal before serving.
    pub fn live_pin_ids(&self) -> Vec<RootPinId> {
        self.serving.root_protection().pins().live_pin_ids()
    }

    pub fn live_pin_ids_after(
        &self,
        after: Option<RootPinId>,
        maximum: usize,
    ) -> Result<Vec<RootPinId>, RootPinDenial> {
        self.serving
            .root_protection()
            .pins()
            .live_pin_ids_after(after, maximum)
    }

    /// Whether open replayed the pin journal. An unrestored table protects
    /// every root and admits no pin operation.
    pub fn restored(&self) -> bool {
        self.serving.root_protection().pins().restored()
    }

    fn settle(
        &self,
        pin: RootPinId,
        append: &mut dyn FnMut(&RootPinEvent) -> Result<(), AppendFate>,
    ) -> Result<(), RootPinDenial> {
        let registry = self.serving.root_protection();
        let pins = registry.pins();
        let mut next = Some(pin);
        while let Some(current) = next {
            if pins.expiry(current)? != RootPinExpiry::Complete {
                return Ok(());
            }
            append(&RootPinEvent::Expired { pin: current }).map_err(storage)?;
            pins.expire(current)?;
            #[cfg(any(test, feature = "certification-test-authority"))]
            crate::physical_runtime::barrier_trace::record_physical_barrier(
                crate::physical_runtime::barrier_trace::PhysicalBarrierEvent::PinExpired {
                    pin: current.ordinal(),
                },
            );
            next = pins.parent(current);
        }
        Ok(())
    }

    fn append(&self, event: &RootPinEvent, write: PhysicalRootPinWrite) -> Result<(), AppendFate> {
        let journal = self
            .serving
            .ordered_journal(OrderedJournalName::physical_root_pins())
            .map_err(|_| AppendFate::NoEffect)?;
        let head = journal
            .head()
            .map_err(|_| AppendFate::NoEffect)?
            .map_or(0, |entry| entry.position());
        let position = head.checked_add(1).ok_or(AppendFate::NoEffect)?;
        journal
            .publish(OrderedJournalPublication::new(
                position,
                event.encode(),
                write.placement,
                write.deadline,
            ))
            .map(|_| ())
            .map_err(classify)
    }
}

fn classify(failure: OrderedJournalPublicationFailure) -> AppendFate {
    use OrderedJournalPublicationFailure as Failure;
    match failure {
        Failure::EmptyPayload
        | Failure::PositionGap { .. }
        | Failure::PositionConflict(_)
        | Failure::AnchorTableFull
        | Failure::Unresolved { .. }
        | Failure::Batch(_)
        | Failure::Idempotency(_)
        | Failure::Preparation(_)
        | Failure::ProvenNoEffect(_)
        | Failure::Read(_) => AppendFate::NoEffect,
        _ => AppendFate::Indeterminate,
    }
}

const fn storage(fate: AppendFate) -> RootPinDenial {
    match fate {
        AppendFate::NoEffect => RootPinDenial::StorageUnavailable,
        AppendFate::Indeterminate => RootPinDenial::StorageIndeterminate,
    }
}
