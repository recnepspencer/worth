//! The Home's whole-frontier retention owner (Store Milestone 4, Phase M4.1).
//!
//! [`DurableHomeRetention`] implements World's retention port over Store's
//! durable root pins: one constant-size pin entry per frontier, restored on
//! reopen before any retirement. The sealed [`HomeRootManifest`] is derived
//! from the pinned root's own journal anchors, so Native, World, Signal and the
//! product-map coordinates all name exactly the pinned frontier.
mod loan;
mod payload;
mod request;
mod review;
pub use review::ReviewFrontierRetention;
mod successor;
pub mod volatile;

pub use loan::HomeFrontierLoan;
pub use request::ApplicationFrontierRetentionDenial;
use std::sync::{Arc, Weak};
use worth_foundational::facade::HomeIncarnation;
use worth_runtime_world::facade::{
    FrontierPinCustody, FrontierPinPage, HomeFrontierComponents, HomeRootManifest, LeaseState,
    LeaseTransition, NestedDropPolicy, PhysicalRootPointer, PinId, PinSpec, PinnedFrontierLease,
    RetentionPortDenial, RuntimeWorldRetentionPort,
};
use worth_store::physical_runtime::stability::durable_pins::{
    PhysicalRootPinWrite, PhysicalRootPins,
};
use worth_store::physical_runtime::{PhysicalMutationDeadline, ServingPhysicalRuntime};
use worth_store::pin_table::{RootPinDenial, RootPinDropPolicy, RootPinId, RootPinState};
use worth_store_ordered_journal::facade::OrderedJournalName;

/// Upper bound for one pin entry's durable write.
const PIN_WRITE_MILLISECONDS: u64 = 30_000;

struct Inner {
    serving: Arc<ServingPhysicalRuntime>,
    incarnation: HomeIncarnation,
    program_digest: [u8; 32],
}

/// Durable whole-Home frontier pins of one serving Home.
#[derive(Clone)]
pub struct DurableHomeRetention {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for DurableHomeRetention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DurableHomeRetention")
            .field("incarnation", &self.inner.incarnation)
            .finish_non_exhaustive()
    }
}

impl DurableHomeRetention {
    pub(crate) fn new(
        serving: Arc<ServingPhysicalRuntime>,
        incarnation: HomeIncarnation,
        program_digest: [u8; 32],
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                serving,
                incarnation,
                program_digest,
            }),
        }
    }

    fn pins(&self) -> Result<PhysicalRootPins<'_>, RetentionPortDenial> {
        self.inner.serving.root_pins().map_err(denial)
    }

    /// Read the pin's recorded state, preserving storage and readmission failures.
    pub fn read_lease_state(&self, pin: PinId) -> Result<Option<LeaseState>, RetentionPortDenial> {
        let pins = self.pins()?;
        let state = pins.state(root_pin(pin));
        if state.is_none() && !pins.restored() {
            return Err(RetentionPortDenial::StorageUnavailable);
        }
        Ok(state.map(lease_state))
    }

    fn write() -> Result<PhysicalRootPinWrite, RetentionPortDenial> {
        Ok(PhysicalRootPinWrite {
            placement: crate::open::physical_admission::placement(),
            deadline: PhysicalMutationDeadline::after_milliseconds(PIN_WRITE_MILLISECONDS)
                .ok_or(RetentionPortDenial::StorageUnavailable)?,
        })
    }

    /// Recompute the sealed frontier of a live pin from its pinned root.
    fn manifest_of(
        &self,
        pins: &PhysicalRootPins<'_>,
        pin: RootPinId,
    ) -> Result<HomeRootManifest, RetentionPortDenial> {
        let generation = pins
            .root_generation(pin)
            .ok_or(RetentionPortDenial::PinNotFound)?;
        let recorded = pins.payload(pin).ok_or(RetentionPortDenial::PinNotFound)?;
        let recorded = payload::decode(&recorded).ok_or(RetentionPortDenial::CorruptManifest)?;
        let head = |journal: &str| -> Result<PhysicalRootPointer, RetentionPortDenial> {
            let name = OrderedJournalName::new(journal)
                .map_err(|_| RetentionPortDenial::CorruptManifest)?;
            let position = pins
                .pinned_journal_head(pin, name)
                .ok_or(RetentionPortDenial::StorageUnavailable)?;
            Ok(PhysicalRootPointer::from_retention_owner(
                generation, position,
            ))
        };
        #[cfg(any(test, feature = "certification-test-authority"))]
        let product_map_root = if M4_OMIT_PRODUCT_MAP_ROOT.with(std::cell::Cell::get) {
            PhysicalRootPointer::from_retention_owner(0, 0)
        } else {
            head("world.branches")?
        };
        #[cfg(not(any(test, feature = "certification-test-authority")))]
        let product_map_root = head("world.branches")?;
        Ok(HomeRootManifest::seal(
            recorded.incarnation,
            generation,
            HomeFrontierComponents {
                native_root: head(
                    worth_store_ordered_journal::facade::RELATIONAL_CANONICAL_COMMITS,
                )?,
                world_root: head("world.occurrences")?,
                signal_root: head("signal.advances")?,
                product_map_root,
            },
            recorded.program_digest,
        ))
    }
}

#[cfg(any(test, feature = "certification-test-authority"))]
thread_local! {
    static M4_OMIT_PRODUCT_MAP_ROOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Certification-only M4 mutant toggle: omits `product_map_root` from real
/// `DurableHomeRetention::manifest_of` frontier capture.
#[cfg(any(test, feature = "certification-test-authority"))]
pub fn certification_set_m4_omit_product_map_root(omit: bool) {
    M4_OMIT_PRODUCT_MAP_ROOT.with(|c| c.set(omit));
}

/// A directory catalog's ability to acquire retention while its Home serves.
pub struct HomeFrontierRetentionSource {
    serving: Weak<ServingPhysicalRuntime>,
    incarnation: HomeIncarnation,
    program_digest: [u8; 32],
}

impl HomeFrontierRetentionSource {
    pub fn acquire(&self) -> Option<DurableHomeRetention> {
        Some(DurableHomeRetention::new(
            self.serving.upgrade()?,
            self.incarnation,
            self.program_digest,
        ))
    }
}

impl DurableHomeRetention {
    pub(crate) fn downgrade(&self) -> HomeFrontierRetentionSource {
        HomeFrontierRetentionSource {
            serving: Arc::downgrade(&self.inner.serving),
            incarnation: self.inner.incarnation,
            program_digest: self.inner.program_digest,
        }
    }

    pub(crate) fn capture_owned_frontier(
        &self,
        spec: PinSpec,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        let pins = self.pins()?;
        let recorded = payload::encode(
            self.inner.incarnation,
            self.inner.program_digest,
            spec.scope,
        );
        let receipt = pins
            .pin_current(
                spec.parent_pin.map(root_pin),
                policy(spec.nested_drop_policy),
                recorded.into(),
                Self::write()?,
            )
            .map_err(denial)?;
        self.lease_from_receipt(&pins, receipt)
    }

    fn lease_from_receipt(
        &self,
        pins: &PhysicalRootPins<'_>,
        receipt: worth_store::physical_runtime::stability::durable_pins::PhysicalRootPinReceipt,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        let manifest = self.manifest_of(pins, receipt.pin())?;
        let pin_id = PinId::from_retention_owner(receipt.pin().ordinal());
        Ok(PinnedFrontierLease::from_retention_owner(
            pin_id,
            manifest,
            Box::new(DurableFrontierCustody {
                retention: self.clone(),
                pin: pin_id,
            }),
        ))
    }

    pub(crate) fn expire_owned_frontier(
        &self,
        pin: PinId,
    ) -> Result<LeaseTransition, RetentionPortDenial> {
        let state = self
            .pins()?
            .expire(root_pin(pin), Self::write()?)
            .map_err(denial)?;
        Ok(LeaseTransition::new(pin, lease_state(state)))
    }

    fn scope_of(
        &self,
        pin: PinId,
    ) -> Result<Option<worth_runtime_world::facade::PinScope>, RetentionPortDenial> {
        self.pins()?
            .payload(root_pin(pin))
            .map(|bytes| {
                payload::decode(&bytes)
                    .map(|record| record.scope)
                    .ok_or(RetentionPortDenial::CorruptManifest)
            })
            .transpose()
    }
}

impl RuntimeWorldRetentionPort for DurableHomeRetention {
    fn capture_and_pin_frontier(
        &self,
        spec: PinSpec,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        review::require_caller_scope(spec.scope)?;
        if let Some(parent) = spec.parent_pin {
            let scope = self
                .scope_of(parent)?
                .ok_or(RetentionPortDenial::ParentPinNotActive)?;
            review::require_caller_scope(scope)?;
        }
        self.capture_owned_frontier(spec)
    }

    fn expire_lease(&self, pin: PinId) -> Result<LeaseTransition, RetentionPortDenial> {
        let scope = self
            .scope_of(pin)?
            .ok_or(RetentionPortDenial::PinNotFound)?;
        review::require_caller_scope(scope)?;
        self.expire_owned_frontier(pin)
    }

    fn lease_state(&self, pin: PinId) -> Option<LeaseState> {
        self.read_lease_state(pin).ok().flatten()
    }

    fn read_pinned_manifest(&self, pin: PinId) -> Result<HomeRootManifest, RetentionPortDenial> {
        let pins = self.pins()?;
        let loan = pins.loan(root_pin(pin)).map_err(denial)?;
        self.manifest_of(&pins, loan.pin())
    }

    fn live_pins_after(
        &self,
        after: Option<PinId>,
        maximum: std::num::NonZeroUsize,
    ) -> Result<FrontierPinPage, RetentionPortDenial> {
        let pins = self.pins()?;
        let examined = pins
            .live_pin_ids_after(after.map(root_pin), maximum.get())
            .map_err(denial)?;
        let next_after = continuation(&examined, maximum);
        let frontier_pins = examined
            .into_iter()
            .filter(|&pin| owns_pin(&pins, pin))
            .map(|pin| PinId::from_retention_owner(pin.ordinal()))
            .collect();
        Ok(FrontierPinPage::from_owner(frontier_pins, next_after))
    }

    fn pinned_manifest(&self, pin: PinId) -> Result<HomeRootManifest, RetentionPortDenial> {
        self.manifest_of(&self.pins()?, root_pin(pin))
    }

    fn settle_drained(&self) -> Result<usize, RetentionPortDenial> {
        self.pins()?.settle_drained(Self::write()?).map_err(denial)
    }
}

fn owns_pin(pins: &PhysicalRootPins<'_>, pin: RootPinId) -> bool {
    pins.payload(pin)
        .is_some_and(|bytes| payload::decode(&bytes).is_some())
}

fn continuation(examined: &[RootPinId], maximum: std::num::NonZeroUsize) -> Option<PinId> {
    if examined.len() < maximum.get() {
        return None;
    }
    examined
        .last()
        .map(|pin| PinId::from_retention_owner(pin.ordinal()))
}

#[derive(Debug)]
struct DurableFrontierCustody {
    retention: DurableHomeRetention,
    pin: PinId,
}

impl FrontierPinCustody for DurableFrontierCustody {
    fn read_pinned_manifest(&self) -> Result<HomeRootManifest, RetentionPortDenial> {
        RuntimeWorldRetentionPort::read_pinned_manifest(&self.retention, self.pin)
    }

    fn release(&self) {
        // A refused or unresolved drop keeps the pin protecting its roots.
        let _ = self.retention.expire_owned_frontier(self.pin);
    }
}

pub(crate) const fn root_pin(pin: PinId) -> RootPinId {
    RootPinId::from_ordinal(pin.ordinal())
}

pub(crate) const fn policy(policy: NestedDropPolicy) -> RootPinDropPolicy {
    match policy {
        NestedDropPolicy::RefuseIfPinnedByChild => RootPinDropPolicy::RefuseIfPinnedByChild,
        NestedDropPolicy::RetainUntilChildrenDrain => RootPinDropPolicy::RetainUntilChildrenDrain,
    }
}

pub(crate) const fn lease_state(state: RootPinState) -> LeaseState {
    match state {
        RootPinState::Active => LeaseState::Active,
        RootPinState::Expiring => LeaseState::Expiring,
        RootPinState::Expired => LeaseState::Expired,
    }
}

pub(crate) const fn denial(denial: RootPinDenial) -> RetentionPortDenial {
    match denial {
        RootPinDenial::PinNotFound | RootPinDenial::DuplicatePin => {
            RetentionPortDenial::PinNotFound
        }
        RootPinDenial::ParentPinNotActive => RetentionPortDenial::ParentPinNotActive,
        RootPinDenial::LeaseExpired => RetentionPortDenial::LeaseExpired,
        RootPinDenial::PinnedByChild => RetentionPortDenial::PinnedByChild,
        RootPinDenial::StorageIndeterminate => RetentionPortDenial::StorageIndeterminate,
        RootPinDenial::Shutdown(_)
        | RootPinDenial::CounterOverflow
        | RootPinDenial::PinIdentityExhausted
        | RootPinDenial::PayloadTooLarge
        | RootPinDenial::PinsUnavailable
        | RootPinDenial::ReclaimFenced
        | RootPinDenial::StorageUnavailable => RetentionPortDenial::StorageUnavailable,
    }
}
