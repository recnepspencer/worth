mod home_retirement;
use home_retirement::PublicationReceiptRetirement;
use std::any::Any;
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};

use worth_runtime_world::facade::{ConsumedCompositePublication, ProductUnpublishedRecoveryHandle};

use super::{runtime::WorthQueryProductRootIdentity, WorthQueryPerformedRelationalProductChange};

struct WorthQueryProductPublicationTerminal {
    publication: Option<ConsumedCompositePublication>,
    conditional_definition_generation: Option<u64>,
    blob_references: Arc<[worth_runtime_world::facade::BlobRef]>,
}

struct WorthQueryProductPublicationCustody {
    terminal: OnceLock<WorthQueryProductPublicationTerminal>,
    retirement: PublicationReceiptRetirement,
    fresh_delivery_available: Mutex<bool>,
    live_successor_observation:
        Mutex<Option<worth_runtime_world::facade::ProductBranchObservation>>,
    output_demand_observation: Mutex<Option<worth_runtime_world::facade::ProductBranchObservation>>,
    client_observation: Mutex<Option<worth_runtime_world::facade::ProductBranchObservation>>,
    retain_live_observation: bool,
    retain_output_demand_observation: bool,
    retain_client_observation: bool,
    root_identity: Arc<WorthQueryProductRootIdentity>,
    _recovery_handle: ProductUnpublishedRecoveryHandle,
}

trait PublicationCustodyBacking: Send + Sync {
    fn as_custody(&self) -> &WorthQueryProductPublicationCustody;
    fn as_custody_mut(&mut self) -> &mut WorthQueryProductPublicationCustody;
}

impl PublicationCustodyBacking for WorthQueryProductPublicationCustody {
    fn as_custody(&self) -> &WorthQueryProductPublicationCustody {
        self
    }

    fn as_custody_mut(&mut self) -> &mut WorthQueryProductPublicationCustody {
        self
    }
}

#[derive(Clone)]
struct SharedPublicationCustody(Arc<dyn PublicationCustodyBacking>);

impl SharedPublicationCustody {
    fn new(custody: WorthQueryProductPublicationCustody) -> Self {
        Self(Arc::new(custody))
    }

    fn get_mut(&mut self) -> Option<&mut WorthQueryProductPublicationCustody> {
        Arc::get_mut(&mut self.0).map(PublicationCustodyBacking::as_custody_mut)
    }
}

impl Deref for SharedPublicationCustody {
    type Target = WorthQueryProductPublicationCustody;

    fn deref(&self) -> &Self::Target {
        self.0.as_custody()
    }
}

/// Fill-once custody allocated before Runtime World can move either owner.
pub struct WorthQueryReservedProductPublicationReceipt {
    blob_source: Option<Arc<worth_runtime_world::facade::GlobalRelationalWorld>>,
    custody: SharedPublicationCustody,
}

/// Named read-only custody shared by committed Query result observers after
/// the linear World handoff was consumed exactly once. The fresh caller's
/// receipt keeps the commit in World history; completed-commit evidence and
/// replay copies are detached so that replay outlives the commit's history.
#[derive(Clone)]
pub struct WorthQueryProductPublicationReceipt {
    custody: SharedPublicationCustody,
    history: Option<WorthQueryCommitHistoryHold>,
}

/// What keeps one performed commit in World history, handed from completed
/// evidence to the fresh caller's receipt exactly once.
#[derive(Clone)]
pub struct WorthQueryCommitHistoryHold {
    _protection: Arc<dyn Any + Send + Sync>,
}

impl WorthQueryReservedProductPublicationReceipt {
    pub fn matches_recovery_handle(&self, handle: &ProductUnpublishedRecoveryHandle) -> bool {
        &self.custody._recovery_handle == handle
    }

    pub fn rebind_unfilled(&mut self, handle: ProductUnpublishedRecoveryHandle) {
        assert!(self.custody.terminal.get().is_none());
        let replacement = Self::new(
            Arc::clone(&self.custody.root_identity),
            handle,
            self.custody.retain_live_observation,
            self.custody.retain_output_demand_observation,
            self.custody.retain_client_observation,
        );
        *self = replacement.with_blob_source(self.blob_source.take());
    }

    pub fn new(
        root_identity: Arc<WorthQueryProductRootIdentity>,
        recovery_handle: ProductUnpublishedRecoveryHandle,
        retain_live_observation: bool,
        retain_output_demand_observation: bool,
        retain_client_observation: bool,
    ) -> Self {
        Self {
            blob_source: None,
            custody: SharedPublicationCustody::new(WorthQueryProductPublicationCustody {
                terminal: OnceLock::new(),
                retirement: PublicationReceiptRetirement::Vacant,
                fresh_delivery_available: Mutex::new(true),
                live_successor_observation: Mutex::new(None),
                output_demand_observation: Mutex::new(None),
                client_observation: Mutex::new(None),
                retain_live_observation,
                retain_output_demand_observation,
                retain_client_observation,
                root_identity,
                _recovery_handle: recovery_handle,
            }),
        }
    }

    #[doc(hidden)]
    pub fn with_blob_source(
        mut self,
        source: Option<Arc<worth_runtime_world::facade::GlobalRelationalWorld>>,
    ) -> Self {
        self.blob_source = source;
        self
    }

    #[doc(hidden)]
    pub fn bind_blob_source(
        &mut self,
        source: Arc<worth_runtime_world::facade::GlobalRelationalWorld>,
    ) {
        self.blob_source = Some(source);
    }

    pub fn fill(
        self,
        mut publication: ConsumedCompositePublication,
        conditional_definition_generation: Option<u64>,
    ) -> WorthQueryProductPublicationReceipt {
        let successor_observation = publication.take_successor_observation();
        let history: Option<Arc<dyn Any + Send + Sync>> = publication
            .take_history_protection()
            .map(|protection| Arc::new(protection) as Arc<dyn Any + Send + Sync>);
        if self.custody.retain_live_observation {
            *self
                .custody
                .live_successor_observation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                successor_observation.as_ref().cloned();
        }
        if self.custody.retain_output_demand_observation {
            *self
                .custody
                .output_demand_observation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                successor_observation.as_ref().cloned();
        }
        if self.custody.retain_client_observation {
            *self
                .custody
                .client_observation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = successor_observation;
        }
        let blob_references = self
            .blob_source
            .as_ref()
            .map_or_else(Arc::default, |world| {
                world.blob_staging().published_references(
                    publication.new_product_head().selected_commit().ordinal(),
                )
            });
        let terminal = WorthQueryProductPublicationTerminal {
            blob_references,
            publication: Some(publication),
            conditional_definition_generation,
        };
        self.custody.terminal.get_or_init(|| terminal);
        WorthQueryProductPublicationReceipt {
            custody: self.custody,
            history: history.map(|protection| WorthQueryCommitHistoryHold {
                _protection: protection,
            }),
        }
    }
}

impl WorthQueryProductPublicationReceipt {
    #[doc(hidden)]
    pub fn attached_blobs(&self) -> &Arc<[worth_runtime_world::facade::BlobRef]> {
        &self
            .custody
            .terminal
            .get()
            .expect("published receipt")
            .blob_references
    }

    fn terminal(&self) -> &WorthQueryProductPublicationTerminal {
        self.custody
            .terminal
            .get()
            .expect("committed publication custody is initialized before exposure")
    }

    pub fn publication(&self) -> &ConsumedCompositePublication {
        self.terminal()
            .publication
            .as_ref()
            .expect("only serving receipt exposes original publication")
    }

    /// Takes this copy's World history protection, leaving it detached.
    pub(crate) fn take_history(&mut self) -> Option<WorthQueryCommitHistoryHold> {
        self.history.take()
    }

    pub fn root_identity(&self) -> Arc<WorthQueryProductRootIdentity> {
        Arc::clone(&self.custody.root_identity)
    }

    pub fn conditional_definition_generation(&self) -> Option<u64> {
        self.terminal().conditional_definition_generation
    }

    pub(crate) fn take_fresh_delivery(&self) -> Option<WorthQueryPerformedRelationalProductChange> {
        let mut available = self
            .custody
            .fresh_delivery_available
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !*available {
            return None;
        }
        *available = false;
        Some(WorthQueryPerformedRelationalProductChange::new(
            self.clone(),
        ))
    }

    /// Discharges the one-shot direct witness without creating a witness to
    /// be dropped. Conditional operations observe the performed commit through
    /// the canonical Relational subscription, whichever writer produced it.
    pub(crate) fn discharge_fresh_delivery(&self) -> bool {
        let mut available = self
            .custody
            .fresh_delivery_available
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !*available {
            return false;
        }
        *available = false;
        true
    }

    pub(crate) fn take_live_successor_observation(
        &self,
    ) -> Option<worth_runtime_world::facade::ProductBranchObservation> {
        self.custody
            .live_successor_observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(crate) fn take_output_demand_observation(
        &self,
    ) -> Option<worth_runtime_world::facade::ProductBranchObservation> {
        self.custody
            .output_demand_observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(crate) fn take_client_observation(
        &self,
    ) -> Option<worth_runtime_world::facade::ProductBranchObservation> {
        self.custody
            .client_observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub fn has_output_demand_observation_for_test(&self) -> bool {
        self.custody
            .output_demand_observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }
}

impl std::fmt::Debug for WorthQueryProductPublicationReceipt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryProductPublicationReceipt")
            .field("commit", self.publication().commit().identity())
            .field("attempt", self.publication().attempt_identity())
            .finish_non_exhaustive()
    }
}

impl PartialEq for WorthQueryProductPublicationReceipt {
    fn eq(&self, other: &Self) -> bool {
        self.publication().commit().identity() == other.publication().commit().identity()
            && self.publication().attempt_identity() == other.publication().attempt_identity()
            && self.conditional_definition_generation() == other.conditional_definition_generation()
    }
}

impl Eq for WorthQueryProductPublicationReceipt {}
