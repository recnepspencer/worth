//! The process's physical authority and the policies it may lease.

use super::{
    AuthorityInner, ConstructionDenial, DeterminismContract, EquivalencePredicate,
    EquivalenceRegistry, ExecutionAuthority, ExecutionAuthorityConfig, ExecutionPolicyDenial,
    ExecutionRequestPolicy, ExecutionResourceLease, LeaseDenial, LeaseNode, LeaseRequest, Ledger,
};
use rayon::ThreadPoolBuilder;
use std::sync::{Arc, Mutex, OnceLock};

static PROCESS_AUTHORITY: OnceLock<()> = OnceLock::new();
static CONSTRUCTION_LOCK: Mutex<()> = Mutex::new(());

impl std::fmt::Display for ConstructionDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyConstructed => {
                f.write_str("the process execution authority was already constructed")
            }
            Self::PoolConstruction(cause) => {
                write!(f, "execution worker pool construction failed: {cause}")
            }
            Self::DuplicateEquivalenceContract(id) => {
                write!(f, "duplicate equivalence contract: {id:?}")
            }
            Self::DuplicateEquivalenceIdentity(id) => {
                write!(f, "duplicate equivalence identity: {id:?}")
            }
        }
    }
}

impl std::error::Error for ConstructionDenial {}

/// One physical authority is permitted for a process lifetime, including after drop.
impl ExecutionAuthority {
    pub fn try_construct(config: ExecutionAuthorityConfig) -> Result<Self, ConstructionDenial> {
        Self::try_construct_with_equivalences(config, [])
    }

    /// Installs an immutable set of comparison contracts at the composition root.
    pub fn try_construct_with_equivalences(
        config: ExecutionAuthorityConfig,
        predicates: impl IntoIterator<Item = EquivalencePredicate>,
    ) -> Result<Self, ConstructionDenial> {
        let _lock = CONSTRUCTION_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if PROCESS_AUTHORITY.get().is_some() {
            return Err(ConstructionDenial::AlreadyConstructed);
        }
        let equivalences = EquivalenceRegistry::new(predicates)?;
        let pool = if !crate::backend::HAS_OS_THREADS {
            None
        } else {
            Some(Arc::new(
                ThreadPoolBuilder::new()
                    .num_threads(config.max_workers.get())
                    .thread_name(|index| format!("worth-execution-{index}"))
                    .build()
                    .map_err(|error| ConstructionDenial::PoolConstruction(error.to_string()))?,
            ))
        };
        let authority = Self {
            inner: Arc::new(AuthorityInner {
                config,
                pool,
                equivalences,
                ledger: Mutex::new(Ledger::default()),
            }),
        };
        PROCESS_AUTHORITY
            .set(())
            .map_err(|()| ConstructionDenial::AlreadyConstructed)?;
        Ok(authority)
    }

    /// Whether this authority can ever lease `policy`: its contract is
    /// registered and its workers and memory fit the process. A refusal is
    /// the one [`Self::request_lease`] makes for every request of `policy`.
    pub fn admits_policy(
        &self,
        policy: &ExecutionRequestPolicy,
    ) -> Result<(), ExecutionPolicyDenial> {
        if let DeterminismContract::ContractEquivalent(id) = policy.determinism()
            && self.inner.equivalences.get(id).is_none()
        {
            return Err(ExecutionPolicyDenial::ContractUnavailable);
        }
        if policy.max_workers().get() > self.inner.config.max_workers.get() {
            return Err(ExecutionPolicyDenial::WorkersExceedAuthority);
        }
        if self.inner.config.charged_memory_bytes.is_some_and(|cap| {
            policy
                .accounting()
                .and_then(|budget| budget.charged_memory_bytes())
                .is_some_and(|bytes| bytes > cap)
        }) {
            return Err(ExecutionPolicyDenial::MemoryExceedsAuthority);
        }
        Ok(())
    }

    pub fn request_lease(
        &self,
        request: LeaseRequest,
    ) -> Result<ExecutionResourceLease<'_>, LeaseDenial> {
        self.request_lease_with_serial_budget(request, None)
    }

    /// Admits a lease whose memory reservations also charge a lease-free
    /// `ExecutionRequest::serial` caller's shared [`crate::SerialMemoryBudget`]
    /// atomically alongside this authority's ledger, preventing over-admission
    /// across overlapping or concurrent holders of that budget.
    pub fn request_lease_within_request(
        &self,
        mut request: LeaseRequest,
        caller: crate::ExecutionRequest<'_, '_>,
    ) -> Result<ExecutionResourceLease<'_>, LeaseDenial> {
        request.deadline = match (request.deadline, caller.deadline()) {
            (Some(left), Some(right)) => Some(left.meet(right)),
            (Some(left), None) => Some(left),
            (None, right) => right,
        };
        self.request_lease_with_serial_budget(request, caller.effective_serial_memory_budget())
    }

    pub(super) fn request_lease_with_serial_budget(
        &self,
        request: LeaseRequest,
        serial_budget: Option<crate::SerialMemoryBudget>,
    ) -> Result<ExecutionResourceLease<'_>, LeaseDenial> {
        self.admits_policy(&request.policy)
            .map_err(|denial| LeaseDenial::refused(denial.into()))?;
        let id = self.inner.next_id();
        Ok(ExecutionResourceLease {
            authority: Arc::clone(&self.inner),
            _authority: std::marker::PhantomData,
            node: Arc::new(LeaseNode {
                accounted: request.policy.accounting().is_some(),
                id,
                parent: None,
                max_workers: request.policy.max_workers().get(),
                posture: request.policy.posture(),
                charged_memory_bytes: request
                    .policy
                    .accounting()
                    .and_then(|budget| budget.charged_memory_bytes()),
                serial_budget,
                usage: super::NodeUsage::default(),
                deadline: request.deadline,
                cancellation: request.cancellation,
                work_ledger: None,
            }),
            policy: request.policy,
        })
    }
}

impl ExecutionResourceLease<'_> {
    /// Move the admitted lease into an owner-consuming operation. The lease
    /// already owns its backing authority and all parent controls.
    pub fn into_owned(self) -> ExecutionResourceLease<'static> {
        ExecutionResourceLease {
            authority: self.authority,
            _authority: std::marker::PhantomData,
            node: self.node,
            policy: self.policy,
        }
    }
}
