//! One writer over the recorded catalog, and the retention its forks pin with.
use super::ledger::HomeForkLedger;
use super::record::{self, HomeForkRecord, MAXIMUM_FRAME_BYTES};
use super::{HomeForkDenial as Denial, HomeForkEntry, HomeForkId, HomeForkManifest};
use crate::home_retention::volatile::VolatileHomeRetention;
use crate::home_retention::{DurableHomeRetention, HomeFrontierLoan};
use crate::query_journal::{ApplicationQueryJournal, QueryJournalPublicationOutcome as Physical};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation, HomeIncarnationDomain};
use worth_runtime_world::facade::{
    HomeRootManifest, LeaseState, NestedDropPolicy, PinId, PinScope, PinSpec, RetentionPortDenial,
    RuntimeWorldRetentionPort,
};
use worth_store::physical_runtime::ServingPhysicalRuntime;

/// The Home's own root pins, as a fork consumes them.
#[derive(Clone, Debug)]
pub enum HomeForkRetention {
    Directory(DurableHomeRetention),
    Memory(VolatileHomeRetention),
}

impl HomeForkRetention {
    fn port(&self) -> &dyn RuntimeWorldRetentionPort {
        match self {
            Self::Directory(owner) => owner,
            Self::Memory(owner) => owner,
        }
    }

    /// Pin the current frontier under `parent`. The pin outlives every handle
    /// and drains only through [`Self::expire`].
    pub fn pin(&self, scope: PinScope, parent: Option<PinId>) -> Result<PinId, Denial> {
        let lease = self.port().capture_and_pin_frontier(PinSpec {
            scope,
            parent_pin: parent,
            nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
        })?;
        Ok(lease.into_catalog_pin().0)
    }

    /// Fence new loans now; release the root once loans and children drain.
    pub fn expire(&self, pin: PinId) -> Result<LeaseState, Denial> {
        match self.port().expire_lease(pin) {
            Ok(transition) => Ok(transition.state()),
            Err(RetentionPortDenial::PinNotFound) => Ok(LeaseState::Expired),
            Err(cause) => Err(cause.into()),
        }
    }

    /// A pin that no longer protects anything has expired.
    pub fn state(&self, pin: PinId) -> LeaseState {
        self.port().lease_state(pin).unwrap_or(LeaseState::Expired)
    }

    /// Complete every expiring pin whose loans and children have drained.
    pub fn settle_drained(&self) -> Result<usize, Denial> {
        Ok(self.port().settle_drained()?)
    }

    /// Hold one reader loan for as long as the returned guard lives.
    pub fn loan(&self, pin: PinId) -> Result<HomeFrontierLoan<'_>, Denial> {
        Ok(match self {
            Self::Directory(owner) => owner.reader_loan(pin)?,
            Self::Memory(owner) => owner.reader_loan(pin)?,
        })
    }

    /// The sealed frontier a pin of this Home keeps.
    pub fn frontier(&self, pin: PinId) -> Result<HomeRootManifest, Denial> {
        Ok(self.port().pinned_manifest(pin)?)
    }

    /// The pins a crash may have left without a record of them. A Memory
    /// Home's pins end with it, so it reports none.
    pub fn pins_in_scope(&self, scope: PinScope) -> Result<Vec<PinId>, Denial> {
        Ok(match self {
            Self::Directory(owner) => owner.pins_in_scope(scope)?,
            Self::Memory(_) => Vec::new(),
        })
    }
}

enum Medium {
    Directory {
        journal: ApplicationQueryJournal,
        serving: Weak<ServingPhysicalRuntime>,
        incarnation: HomeIncarnation,
        program_digest: [u8; 32],
    },
    Memory(VolatileHomeRetention),
}

/// Every fork of one Home, live and retired. A Directory Home records each
/// step before it returns; a Memory Home keeps them while it is open.
pub struct HomeForkCatalog {
    home: HomeIdentity,
    medium: Medium,
    state: Mutex<Option<CatalogState>>,
}

#[derive(Default)]
struct CatalogState {
    ledger: HomeForkLedger,
    /// The one record whose physical fate its request did not learn.
    unresolved: Option<HomeForkRecord>,
}

impl std::fmt::Debug for HomeForkCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HomeForkCatalog")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

mod settlement;

impl HomeForkCatalog {
    pub(crate) fn directory(
        serving: &Arc<ServingPhysicalRuntime>,
        home: HomeIdentity,
        incarnation: HomeIncarnation,
        program_digest: [u8; 32],
    ) -> Self {
        Self {
            home,
            medium: Medium::Directory {
                journal: ApplicationQueryJournal::new(serving, super::HOME_FORKS_JOURNAL),
                serving: Arc::downgrade(serving),
                incarnation,
                program_digest,
            },
            state: Mutex::new(None),
        }
    }

    /// The catalog of a Memory Home, pinning through its volatile roots.
    pub fn memory(home: HomeIdentity, retention: VolatileHomeRetention) -> Self {
        Self {
            home,
            medium: Medium::Memory(retention),
            state: Mutex::new(Some(CatalogState::default())),
        }
    }

    pub fn retention(&self) -> Result<HomeForkRetention, Denial> {
        Ok(match &self.medium {
            Medium::Directory {
                serving,
                incarnation,
                program_digest,
                ..
            } => HomeForkRetention::Directory(DurableHomeRetention::new(
                serving.upgrade().ok_or(Denial::OwnerUnavailable)?,
                *incarnation,
                *program_digest,
            )),
            Medium::Memory(retention) => HomeForkRetention::Memory(retention.clone()),
        })
    }

    /// Fold the whole recorded catalog, once, before the Home serves.
    pub fn readmit(&self, request: &ExecutionRequest<'_, '_>) -> Result<(), Denial> {
        let mut slot = self.state();
        let Medium::Directory { journal, .. } = &self.medium else {
            return Ok(());
        };
        if slot.is_some() {
            return Ok(());
        }
        let mut ledger = HomeForkLedger::default();
        loop {
            let position = ledger.position().checked_add(1).ok_or(Denial::Malformed)?;
            let Some(frame) = journal.read_frame(request, position, MAXIMUM_FRAME_BYTES)? else {
                break;
            };
            let record = record::decode(self.home, position, &frame)?;
            ledger.apply(position, record::digest(&frame), record)?;
        }
        journal.admit_prefix(ledger.position(), ledger.digest(), request)?;
        *slot = Some(CatalogState {
            ledger,
            unresolved: None,
        });
        Ok(())
    }

    /// Service requires the recorded catalog, and nothing of unknown fate.
    pub(crate) fn require_admitted(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let admitted = self.state().is_some();
        match &self.medium {
            Medium::Directory { journal, .. } => Ok(journal.require_admitted(admitted, request)?),
            Medium::Memory(_) => Ok(()),
        }
    }

    pub fn entries(&self) -> Result<Vec<HomeForkEntry>, Denial> {
        self.read(|ledger| Ok(ledger.entries()))
    }

    pub fn entry(&self, id: HomeForkId) -> Result<HomeForkEntry, Denial> {
        self.read(|ledger| ledger.entry(id).cloned())
    }

    pub fn named(&self, name: &str) -> Result<Option<HomeForkEntry>, Denial> {
        self.read(|ledger| Ok(ledger.named(name).cloned()))
    }

    /// A fresh domain for a fork about to be declared.
    pub fn mint_domain() -> Result<HomeIncarnationDomain, Denial> {
        let mut entropy = [0; 32];
        getrandom::fill(&mut entropy).map_err(|_| Denial::EntropyUnavailable)?;
        HomeIncarnationDomain::from_entropy(entropy).ok_or(Denial::EntropyUnavailable)
    }

    /// Record a fork before anything of it exists.
    pub fn declare(
        &self,
        request: &ExecutionRequest<'_, '_>,
        manifest: HomeForkManifest,
    ) -> Result<HomeForkId, Denial> {
        self.record(request, HomeForkRecord::Declared(manifest))
            .map(HomeForkId)
    }

    /// Pin the Home's current frontier for a declared fork.
    pub fn pin(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
    ) -> Result<PinId, Denial> {
        let entry = self.entry(fork)?;
        let parent = match entry.manifest.parent {
            None => None,
            Some(parent) => Some(self.entry(parent)?.pin.ok_or(Denial::ParentUnavailable)?),
        };
        let pin = self.retention()?.pin(entry.manifest.pin_scope(), parent)?;
        self.record(request, HomeForkRecord::Pinned { fork, pin })?;
        Ok(pin)
    }

    pub fn publish(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
    ) -> Result<(), Denial> {
        self.record(request, HomeForkRecord::Published { fork })
            .map(drop)
    }

    pub fn set_clock(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
        unix_nanos: u64,
    ) -> Result<(), Denial> {
        self.record(request, HomeForkRecord::ClockSet { fork, unix_nanos })
            .map(drop)
    }

    pub fn prepare_dry_run(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
        target: [u8; 32],
    ) -> Result<(), Denial> {
        self.record(request, HomeForkRecord::DryRunPrepared { fork, target })
            .map(drop)
    }

    pub fn void_dry_run(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
    ) -> Result<(), Denial> {
        self.record(request, HomeForkRecord::DryRunVoided { fork })
            .map(drop)
    }

    /// Fence the fork: its sessions, children and clock refuse from here on.
    pub fn begin_retirement(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
    ) -> Result<(), Denial> {
        self.record(request, HomeForkRecord::Retiring { fork })
            .map(drop)
    }

    /// Release the fork's pins. `Retired` is recorded once no pin protects it.
    pub fn finish_retirement(
        &self,
        request: &ExecutionRequest<'_, '_>,
        fork: HomeForkId,
    ) -> Result<LeaseState, Denial> {
        let entry = self.entry(fork)?;
        let retention = self.retention()?;
        let mut pins = retention.pins_in_scope(entry.manifest.pin_scope())?;
        pins.extend(entry.pin.filter(|pin| !pins.contains(pin)));
        let mut remaining = LeaseState::Expired;
        for pin in pins {
            if retention.expire(pin)? != LeaseState::Expired {
                remaining = LeaseState::Expiring;
            }
        }
        if remaining == LeaseState::Expired {
            self.record(request, HomeForkRecord::Retired { fork })?;
        }
        Ok(remaining)
    }

    fn record(
        &self,
        request: &ExecutionRequest<'_, '_>,
        record: HomeForkRecord,
    ) -> Result<u64, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        state.ledger.check(&record)?;
        self.write(request, state, record)
    }

    /// Write one record at the next position and fold it. A record whose fate
    /// this request did not learn stays with the catalog, to be settled first.
    fn write(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CatalogState,
        record: HomeForkRecord,
    ) -> Result<u64, Denial> {
        let position = state
            .ledger
            .position()
            .checked_add(1)
            .ok_or(Denial::Malformed)?;
        let frame = record::encode(self.home, position, &record);
        if let Medium::Directory { journal, .. } = &self.medium {
            match settle(journal, request, position, &frame) {
                Ok(()) => {}
                Err(cause @ (Denial::Execution(_) | Denial::PublicationUnresolved)) => {
                    state.unresolved = Some(record);
                    return Err(cause);
                }
                Err(cause) => return Err(cause),
            }
        }
        state
            .ledger
            .apply(position, record::digest(&frame), record)?;
        Ok(position)
    }

    fn read<T>(
        &self,
        read: impl FnOnce(&HomeForkLedger) -> Result<T, Denial>,
    ) -> Result<T, Denial> {
        read(
            &self
                .state()
                .as_ref()
                .ok_or(Denial::OwnerUnavailable)?
                .ledger,
        )
    }

    fn state(&self) -> MutexGuard<'_, Option<CatalogState>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Drive one record to its fate on the calling request.
fn settle(
    journal: &ApplicationQueryJournal,
    request: &ExecutionRequest<'_, '_>,
    position: u64,
    frame: &[u8],
) -> Result<(), Denial> {
    loop {
        match journal.advance(request, position, frame) {
            Physical::Committed { .. } => return Ok(()),
            Physical::ProvenNoEffect { position, digest } => {
                journal.acknowledge_no_effect(position, digest)?;
                return Err(Denial::RecordNotWritten);
            }
            Physical::Refused(cause) => return Err(cause.into()),
            Physical::Unresolved => return Err(Denial::PublicationUnresolved),
            Physical::Pending => {
                request.consult().map_err(Denial::Execution)?;
                std::thread::yield_now();
            }
        }
    }
}
