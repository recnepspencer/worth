//! Custody for one root pin published by the led mutation itself.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::{PhysicalRootPinReceipt, PhysicalRootPins, RootPinEvent, MAXIMUM_PIN_PAYLOAD_BYTES};
use crate::physical_runtime::stability::RootProtectionRegistry;
use crate::physical_runtime::{RuntimeIdentity, ServingPhysicalRuntime};
use crate::pin_table::{RootPinDenial, RootPinDropPolicy, RootPinId};

/// The call may offer one required pin to its Home's led canonical commit.
/// The pin enters the table only when the publication installs its root.
#[must_use]
struct PhysicalSuccessorPinScope {
    offer: Rc<Offer>,
}

struct Offer {
    runtime: RuntimeIdentity,
    request: Arc<SuccessorPinRequest>,
    offered: std::cell::Cell<bool>,
}

thread_local! {
    static OFFERS: RefCell<Vec<Rc<Offer>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug)]
pub(in crate::physical_runtime) struct SuccessorRootPin {
    identity: RootPinId,
    request: Arc<SuccessorPinRequest>,
}

#[derive(Debug)]
pub(in crate::physical_runtime) struct SuccessorPinRequest {
    policy: RootPinDropPolicy,
    payload: Vec<u8>,
    receipt: OnceLock<PhysicalRootPinReceipt>,
}

impl<'runtime> PhysicalRootPins<'runtime> {
    pub fn with_required_successor<T>(
        &self,
        policy: RootPinDropPolicy,
        payload: Vec<u8>,
        body: impl FnOnce() -> T,
    ) -> Result<(T, Option<PhysicalRootPinReceipt>), RootPinDenial> {
        if payload.len() > MAXIMUM_PIN_PAYLOAD_BYTES {
            return Err(RootPinDenial::PayloadTooLarge);
        }
        if self.serving.successor_pin_scope_active() {
            return Err(RootPinDenial::StorageUnavailable);
        }
        if self.serving.root_pins().is_err() {
            return Err(RootPinDenial::StorageUnavailable);
        }
        let offer = Rc::new(Offer {
            runtime: self.serving.runtime_identity(),
            request: Arc::new(SuccessorPinRequest {
                policy,
                payload,
                receipt: OnceLock::new(),
            }),
            offered: std::cell::Cell::new(false),
        });
        OFFERS.with(|offers| offers.borrow_mut().push(offer.clone()));
        let scope = PhysicalSuccessorPinScope { offer };
        let result = body();
        Ok((result, scope.offer.request.receipt.get().copied()))
    }
}

impl Drop for PhysicalSuccessorPinScope {
    fn drop(&mut self) {
        let _ = OFFERS.try_with(|offers| {
            offers
                .borrow_mut()
                .retain(|offer| !Rc::ptr_eq(offer, &self.offer));
        });
    }
}

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn successor_pin_scope_active(&self) -> bool {
        OFFERS.with(|offers| {
            offers
                .borrow()
                .iter()
                .any(|offer| offer.runtime == self.runtime_identity())
        })
    }

    pub fn requires_successor_root_pin(&self) -> bool {
        self.successor_pin_scope_active()
    }

    pub(in crate::physical_runtime) fn take_successor_root_pin(
        &self,
    ) -> Option<Arc<SuccessorPinRequest>> {
        OFFERS.with(|offers| {
            let offers = offers.borrow();
            let offer = offers
                .iter()
                .rev()
                .find(|offer| offer.runtime == self.runtime_identity())?;
            (!offer.offered.replace(true)).then(|| offer.request.clone())
        })
    }
}

impl SuccessorPinRequest {
    /// The caller holds the pin journal lock ahead of the Home journal writer.
    pub(in crate::physical_runtime) fn reserve(
        self: Arc<Self>,
        registry: &RootProtectionRegistry,
    ) -> Result<Arc<SuccessorRootPin>, RootPinDenial> {
        Ok(Arc::new(SuccessorRootPin {
            identity: registry.pins().reserve_identity()?,
            request: self,
        }))
    }
}

impl SuccessorRootPin {
    pub(in crate::physical_runtime) fn payload(&self) -> Vec<u8> {
        RootPinEvent::AcquireSuccessor {
            pin: self.identity,
            policy: self.request.policy,
            payload: self.request.payload.clone(),
        }
        .encode()
    }

    /// Called with the current-root publication lock still held.
    pub(in crate::physical_runtime) fn install(
        &self,
        registry: &RootProtectionRegistry,
        root: &DurablePhysicalRootManifest,
    ) -> Result<(), RootPinDenial> {
        registry.pins().pin_publication(
            self.identity,
            root,
            self.request.policy,
            self.request.payload.clone(),
        )?;
        self.request
            .receipt
            .set(PhysicalRootPinReceipt {
                pin: self.identity,
                root_generation: root.generation(),
            })
            .map_err(|_| RootPinDenial::DuplicatePin)
    }
}
