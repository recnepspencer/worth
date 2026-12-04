pub mod lifecycle_count;
use lifecycle_count::{acquire, record_one_saturating};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use worth_relational::facade::{
    branch::{
        AdmittedRelationalBranchBasis, RelationalBranchBasisDescriptor,
        RelationalBranchRetentionTerminalOutcome,
    },
    history::BranchId,
    snapshots::SnapshotId,
};

#[derive(Default)]
pub struct WorthQueryApplicationBasisRegistryState {
    pub active: AtomicUsize,
    pub peak_active: AtomicUsize,
    pub acquisitions: AtomicUsize,
}

#[derive(Default)]
pub struct WorthQueryApplicationBasisRegistry {
    state: Arc<WorthQueryApplicationBasisRegistryState>,
}

/// Read-only view of the query bases this runtime holds open.
///
/// Get one from `application_query_basis_observer` and call `observe` for a
/// point-in-time count. Observing grants nothing and changes nothing.
#[derive(Clone)]
pub struct WorthQueryApplicationBasisObserver {
    state: Arc<WorthQueryApplicationBasisRegistryState>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationBasisIdentity {
    runtime_instance_id: u64,
    branch_id: BranchId,
    snapshot_id: SnapshotId,
    descriptor: RelationalBranchBasisDescriptor,
    selection: WorthQueryApplicationBasisSelectionIdentity,
}

/// Descriptive origin of this exact snapshot; it grants no read authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationBasisSelectionIdentity {
    Relational,
    Product(crate::basis::WorthQueryProductBranchReadIdentity),
}

impl WorthQueryApplicationBasisIdentity {
    /// Physical Relational clone backing; world selection custody remains shared.
    pub fn retained_clone_heap_bytes(&self) -> Option<u64> {
        Self::clone_heap_bytes(&self.branch_id, &self.descriptor)
    }

    /// Price the actual selected descriptor before constructing its Query identity.
    pub fn retained_basis_clone_heap_bytes(basis: &AdmittedRelationalBranchBasis) -> Option<u64> {
        Self::clone_heap_bytes(basis.identity().branch_id(), basis.descriptor())
    }

    fn clone_heap_bytes(
        branch_id: &BranchId,
        descriptor: &RelationalBranchBasisDescriptor,
    ) -> Option<u64> {
        let strings = branch_id
            .0
            .len()
            .checked_add(descriptor.branch_id().owned_retained_bytes())?
            .checked_add(descriptor.reference().branch_id().owned_retained_bytes())?;
        let parents = match descriptor.reference().target() {
            worth_foundational::FoundationalBranchTarget::Empty => 0,
            worth_foundational::FoundationalBranchTarget::Basis(target) => {
                std::alloc::Layout::array::<u64>(target.parent_commit_ids().len())
                    .ok()?
                    .size()
            }
        };
        u64::try_from(strings.checked_add(parents)?).ok()
    }

    pub fn new(
        runtime_instance_id: u64,
        branch_id: BranchId,
        snapshot_id: SnapshotId,
        descriptor: RelationalBranchBasisDescriptor,
        selection: WorthQueryApplicationBasisSelectionIdentity,
    ) -> Self {
        Self {
            runtime_instance_id,
            branch_id,
            snapshot_id,
            descriptor,
            selection,
        }
    }

    pub const fn runtime_instance_id(&self) -> u64 {
        self.runtime_instance_id
    }

    pub fn branch_id(&self) -> &BranchId {
        &self.branch_id
    }

    pub const fn snapshot_id(&self) -> SnapshotId {
        self.snapshot_id
    }

    pub fn descriptor(&self) -> &RelationalBranchBasisDescriptor {
        &self.descriptor
    }

    pub fn selection(&self) -> &WorthQueryApplicationBasisSelectionIdentity {
        &self.selection
    }

    pub fn set_selection(&mut self, selection: WorthQueryApplicationBasisSelectionIdentity) {
        self.selection = selection;
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationBasisReleaseReceipt {
    identity: WorthQueryApplicationBasisIdentity,
    outcome: WorthQueryApplicationBasisReleaseOutcome,
}

/// Distinguishes physical Native resource release from ending one local share
/// while another admitted Query owner retains the same resources.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationBasisReleaseOutcome {
    NativeResourcesReleased {
        snapshot_released: bool,
        relational_retention: RelationalBranchRetentionTerminalOutcome,
    },
    /// This local Query share ended; another admitted share still owns the
    /// authentic snapshot, Native retention and program interpretation.
    SharedCustodyRetained,
}

impl WorthQueryApplicationBasisReleaseReceipt {
    pub fn new(
        identity: WorthQueryApplicationBasisIdentity,
        outcome: WorthQueryApplicationBasisReleaseOutcome,
    ) -> Self {
        Self { identity, outcome }
    }

    pub fn identity(&self) -> &WorthQueryApplicationBasisIdentity {
        &self.identity
    }

    pub const fn released(&self) -> bool {
        self.outcome.released()
    }

    pub const fn custody_released(&self) -> bool {
        self.outcome.custody_released()
    }

    pub const fn outcome(&self) -> WorthQueryApplicationBasisReleaseOutcome {
        self.outcome
    }
}

impl WorthQueryApplicationBasisReleaseOutcome {
    /// Whether this release physically closed both native resources.
    pub const fn released(self) -> bool {
        matches!(
            self,
            Self::NativeResourcesReleased {
                snapshot_released: true,
                relational_retention: RelationalBranchRetentionTerminalOutcome::Released,
            }
        )
    }

    /// Whether this lease surrendered its complete local custody. A surviving
    /// shared owner is explicitly distinct from physical native release.
    pub const fn custody_released(self) -> bool {
        self.released() || matches!(self, Self::SharedCustodyRetained)
    }

    pub const fn snapshot_released(self) -> bool {
        matches!(
            self,
            Self::NativeResourcesReleased {
                snapshot_released: true,
                ..
            }
        )
    }

    pub const fn relational_retention(self) -> Option<RelationalBranchRetentionTerminalOutcome> {
        match self {
            Self::NativeResourcesReleased {
                relational_retention,
                ..
            } => Some(relational_retention),
            Self::SharedCustodyRetained => None,
        }
    }
}

/// Point-in-time counts of query bases: how many are open now, the most ever
/// open at once, and how many were ever acquired.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationBasisObservation {
    active: usize,
    peak_active: usize,
    acquisitions: usize,
}

#[derive(Debug)]
pub enum WorthQueryApplicationBasisRegistrationDenial {
    Basis(worth_relational::facade::branch::RelationalBranchBasisDenial),
    Snapshot(worth_relational::facade::snapshots::RelationalSnapshotAdmissionDenial),
}

impl WorthQueryApplicationBasisRegistry {
    pub fn observer(&self) -> WorthQueryApplicationBasisObserver {
        WorthQueryApplicationBasisObserver {
            state: Arc::clone(&self.state),
        }
    }

    pub fn record_acquisition(&self) -> Arc<WorthQueryApplicationBasisRegistryState> {
        let active = acquire(&self.state.active, 1)
            .expect("live application-query basis count cannot overflow");
        record_one_saturating(&self.state.acquisitions);
        self.state.peak_active.fetch_max(active, Ordering::AcqRel);
        Arc::clone(&self.state)
    }
}

impl WorthQueryApplicationBasisObserver {
    pub fn observe(&self) -> WorthQueryApplicationBasisObservation {
        WorthQueryApplicationBasisObservation {
            active: self.state.active.load(Ordering::Acquire),
            peak_active: self.state.peak_active.load(Ordering::Acquire),
            acquisitions: self.state.acquisitions.load(Ordering::Acquire),
        }
    }
}

impl WorthQueryApplicationBasisObservation {
    pub const fn active(self) -> usize {
        self.active
    }

    pub const fn peak_active(self) -> usize {
        self.peak_active
    }

    pub const fn acquisitions(self) -> usize {
        self.acquisitions
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationSnapshotRelease {
    NativeSnapshotReleased,
    SharedBasisRelease(WorthQueryApplicationBasisReleaseOutcome),
}

impl WorthQueryApplicationSnapshotRelease {
    pub const fn snapshot_released(self) -> bool {
        match self {
            Self::NativeSnapshotReleased => true,
            Self::SharedBasisRelease(outcome) => outcome.snapshot_released(),
        }
    }

    pub const fn custody_released(self) -> bool {
        match self {
            Self::NativeSnapshotReleased => true,
            Self::SharedBasisRelease(outcome) => outcome.custody_released(),
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryApplicationBasisRegistrationDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Basis(..) => description!(
            "query.runtime.application_basis_registration.basis",
            InvalidInput,
            "Application basis registration: basis.",
        ),
        Self::Snapshot(..) => description!(
            "query.runtime.application_basis_registration.snapshot",
            InvalidInput,
            "Application basis registration: snapshot.",
        ),
    }
});

impl std::error::Error for WorthQueryApplicationBasisRegistrationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Basis(cause) => Some(cause),
            Self::Snapshot(cause) => Some(cause),
        }
    }
}
