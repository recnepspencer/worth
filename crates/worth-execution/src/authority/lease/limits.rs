use std::sync::Arc;

use worth_foundational::{ExecutionFallbackCause, ExecutionPosture, ExecutionRequestPolicy};

use super::{
    CancellationToken, ExecutionLeaseStatus, ExecutionResourceLease, LeaseDenial, LeaseNode,
    LeaseRequest,
};

impl<'a> ExecutionResourceLease<'a> {
    pub fn status(&self) -> ExecutionLeaseStatus {
        ExecutionLeaseStatus {
            node: Arc::clone(&self.node),
        }
    }
    pub fn child(&self, request: LeaseRequest) -> Result<Self, LeaseDenial> {
        if request.policy.determinism() != self.policy.determinism() {
            return Err(LeaseDenial::refused(
                LeaseDenial::EquivalenceContractUnavailable,
            ));
        }
        if request.policy.max_workers().get() > self.node.max_workers {
            return Err(LeaseDenial::refused(LeaseDenial::WorkerLimitExceedsParent));
        }
        if self.node.charged_memory_bytes.is_some_and(|parent| {
            request
                .policy
                .accounting()
                .and_then(|budget| budget.charged_memory_bytes())
                .is_some_and(|child| child > parent)
        }) {
            return Err(LeaseDenial::refused(LeaseDenial::MemoryLimitExceedsParent));
        }
        if self
            .policy
            .accounting()
            .and_then(|budget| budget.work_ceiling())
            .is_some_and(|parent| {
                request
                    .policy
                    .accounting()
                    .and_then(|budget| budget.work_ceiling())
                    .is_none_or(|child| child > parent)
            })
        {
            return Err(LeaseDenial::refused(LeaseDenial::WorkLimitExceedsParent));
        }
        Ok(self.child_from_validated_request(request))
    }

    /// Creates an independently controlled child with this lease's exact policy.
    /// The parent remains unchanged; its cancellation and earlier deadline still
    /// constrain the child, and memory reservations charge the same lineage.
    /// While a worker descending from this lease runs on this thread, the child
    /// descends from that worker: a child beside it could never be used there.
    pub fn controlled_child(
        &self,
        cancellation: CancellationToken,
        deadline: Option<crate::MonotonicDeadline>,
    ) -> Self {
        let active = self.current_descendant();
        let parent = active.as_ref().unwrap_or(self);
        parent.child_from_validated_request(LeaseRequest {
            policy: self.policy,
            deadline,
            cancellation,
        })
    }

    /// Whether this lease is `ancestor` itself or sits below it in the same
    /// authority's lineage. A sibling, a parent or another authority's lease
    /// does not descend from it.
    pub fn descends_from(&self, ancestor: &ExecutionResourceLease<'_>) -> bool {
        Arc::ptr_eq(&self.authority, &ancestor.authority)
            && std::iter::successors(Some(self.node.as_ref()), |node| node.parent.as_deref())
                .any(|node| node.id == ancestor.node.id)
    }

    /// Creates a child lease that also charges any enclosing active serial
    /// lineage alongside this lease's existing serial lineage, deduplicated so
    /// shared ledgers are charged once.
    pub fn child_within_request(&self, caller: crate::ExecutionRequest<'_, '_>) -> Self {
        let active = self.current_descendant();
        let parent = active.as_ref().unwrap_or(self);
        let merged = match (
            caller.effective_serial_memory_budget(),
            parent.lineage_serial_budget(),
        ) {
            (Some(effective), Some(existing)) => Some(effective.within_parent(existing)),
            (Some(effective), None) => Some(effective),
            (None, Some(existing)) => Some(existing.clone()),
            (None, None) => None,
        };
        let attached = match (merged, parent.lineage_serial_budget()) {
            (Some(merged), Some(existing)) if merged.same_lineage(existing) => None,
            (merged, _) => merged,
        };
        parent.child_from_validated_request_with_serial_budget(
            LeaseRequest {
                policy: self.policy,
                deadline: caller.deadline(),
                cancellation: CancellationToken::new(),
            },
            attached,
        )
    }

    fn child_from_validated_request(&self, request: LeaseRequest) -> Self {
        self.child_from_validated_request_with_serial_budget(request, None)
    }

    fn child_from_validated_request_with_serial_budget(
        &self,
        request: LeaseRequest,
        serial_budget: Option<crate::SerialMemoryBudget>,
    ) -> Self {
        Self {
            authority: Arc::clone(&self.authority),
            _authority: std::marker::PhantomData,
            node: Arc::new(LeaseNode {
                accounted: request.policy.accounting().is_some(),
                id: self.authority.next_id(),
                parent: Some(Arc::clone(&self.node)),
                max_workers: request.policy.max_workers().get(),
                posture: request.policy.posture(),
                charged_memory_bytes: request
                    .policy
                    .accounting()
                    .and_then(|budget| budget.charged_memory_bytes()),
                serial_budget,
                usage: super::NodeUsage::default(),
                work_ledger: self.node.work_ledger.clone(),
                deadline: match (self.node.deadline.clone(), request.deadline) {
                    (Some(parent), Some(child)) => Some(parent.meet(child)),
                    (Some(parent), None) => Some(parent),
                    (None, child) => child,
                },
                cancellation: request.cancellation,
            }),
            policy: request.policy,
        }
    }

    pub fn policy(&self) -> &ExecutionRequestPolicy {
        &self.policy
    }

    /// An accounted ancestor cannot be bypassed by a worker-only descendant.
    pub fn has_accounting(&self) -> bool {
        self.policy.accounting().is_some()
            || self.authority.config.charged_memory_bytes.is_some()
            || std::iter::successors(Some(self.node.as_ref()), |node| node.parent.as_deref())
                .any(|node| node.accounted || node.serial_budget.is_some())
            || (self.current_descendant().is_some()
                && crate::backend::RunLimits::parent_accounted())
    }

    /// Resolves the admitted partition placement for this lease. The parallel
    /// width is a ceiling. Available slots and batch size can reduce it.
    pub fn placement(&self) -> crate::workers::ExecutionPlacement {
        use crate::workers::ExecutionPlacement;

        if self.serial_cause().is_some() {
            ExecutionPlacement::Serial
        } else {
            ExecutionPlacement::Parallel {
                max_workers: self.policy.max_workers(),
            }
        }
    }

    pub fn resolved_posture(&self) -> ExecutionPosture {
        match self.placement() {
            crate::workers::ExecutionPlacement::Serial => ExecutionPosture::Serial,
            crate::workers::ExecutionPlacement::Parallel { .. } => ExecutionPosture::Automatic,
        }
    }

    /// Why the lease resolves serial, if it does: the platform, a serial
    /// posture anywhere in its lineage, or a single worker.
    pub(crate) fn serial_cause(&self) -> Option<ExecutionFallbackCause> {
        if !crate::backend::HAS_OS_THREADS {
            Some(ExecutionFallbackCause::PlatformSerial)
        } else if self
            .lineage()
            .any(|node| node.posture == ExecutionPosture::Serial)
        {
            Some(ExecutionFallbackCause::PolicySerial)
        } else if self.node.max_workers == 1 {
            Some(ExecutionFallbackCause::WorkerLimit)
        } else {
            None
        }
    }

    pub fn is_cancelled(&self) -> bool {
        let mut node = Some(self.node.as_ref());
        while let Some(current) = node {
            if current.cancellation.is_cancelled() {
                return true;
            }
            node = current.parent.as_deref();
        }
        false
    }

    pub fn deadline_elapsed(&self) -> bool {
        self.node
            .deadline
            .as_ref()
            .is_some_and(|deadline| deadline.is_elapsed())
    }

    pub(crate) fn deadline(&self) -> Option<crate::MonotonicDeadline> {
        self.node.deadline.clone()
    }
}

impl ExecutionLeaseStatus {
    pub(crate) fn stop(&self) -> Option<crate::backend::KernelStop> {
        use crate::backend::KernelStop;
        if self.is_cancelled() {
            Some(KernelStop::Cancelled)
        } else if self.deadline_elapsed() {
            Some(KernelStop::DeadlineElapsed)
        } else {
            None
        }
    }

    pub fn is_cancelled(&self) -> bool {
        let mut node = Some(self.node.as_ref());
        while let Some(current) = node {
            if current.cancellation.is_cancelled() {
                return true;
            }
            node = current.parent.as_deref();
        }
        false
    }

    pub fn deadline_elapsed(&self) -> bool {
        self.node
            .deadline
            .as_ref()
            .is_some_and(|deadline| deadline.is_elapsed())
    }

    /// Whether this lineage already observes every cancellation `other`
    /// observes: `other` names this node or one of its ancestors.
    pub(crate) fn covers(&self, other: &Self) -> bool {
        std::iter::successors(Some(&self.node), |node| node.parent.as_ref())
            .any(|node| Arc::ptr_eq(node, &other.node))
    }

    /// The cancellation token of every node, tip first.
    pub(crate) fn cancellation_tokens(&self) -> impl Iterator<Item = CancellationToken> + '_ {
        std::iter::successors(Some(self.node.as_ref()), |node| node.parent.as_deref())
            .map(|node| node.cancellation.clone())
    }
}
