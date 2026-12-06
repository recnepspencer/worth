//! Shared projection membership reserves the exact target before durable I/O.
use super::{branch_projection::BranchProjection, BridgeAuthoredBranchDenial as D};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use worth_foundational::facade::{DurableSignalBranchIdentity, SignalBranchAdvanceIdentity};

pub(in crate::conditional_execution) enum BranchSlot {
    Serving {
        projection: Arc<BranchProjection>,
        _memory: Option<worth_execution::ExecutionMemoryReservation>,
    },
    Reserved {
        memory: Option<worth_execution::ExecutionMemoryReservation>,
    },
    ReadmissionRequired(SignalBranchAdvanceIdentity),
}

pub(crate) struct BranchRegistry {
    pub(super) signals: Mutex<
        BTreeMap<worth_signal::facade::branch::SignalBranchIdentity, DurableSignalBranchIdentity>,
    >,
    pub(in crate::conditional_execution) slots:
        Mutex<BTreeMap<DurableSignalBranchIdentity, BranchSlot>>,
}
impl BranchRegistry {
    pub(in crate::conditional_execution) fn new(
        branches: BTreeMap<DurableSignalBranchIdentity, BranchSlot>,
    ) -> Arc<Self> {
        let mut signals = BTreeMap::new();
        for (branch, slot) in &branches {
            if let BranchSlot::Serving { projection, .. } = slot {
                let state = projection
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                assert!(
                    signals
                        .insert(state.signal_branch.clone(), *branch)
                        .is_none(),
                    "Signal branch identities identify one actual branch"
                );
            }
        }
        Arc::new(Self {
            signals: Mutex::new(signals),
            slots: Mutex::new(branches),
        })
    }
    pub(crate) fn with_branch_registry<R>(
        &self,
        graph: u64,
        signal_branch: &worth_signal::facade::branch::SignalBranchIdentity,
        inspect: impl FnOnce(&crate::correspondence::AdmittedSemanticDependencyRegistry) -> R,
    ) -> Result<R, crate::facade::RuntimeWorldCorrespondenceAdmissionDenial> {
        use crate::facade::RuntimeWorldCorrespondenceAdmissionDenial as Denial;
        let refusal = || Denial::AuthoredBranchUnavailable {
            signal_graph_instance_id: graph,
        };
        let branch = {
            // Fork cutover holds slots while inserting the Signal identity.
            // Release this index before looking up the projection in slots.
            let signals = self.signals.lock().map_err(|_| refusal())?;
            signals.get(signal_branch).copied().ok_or_else(refusal)?
        };
        let projection = self.projection(branch).map_err(|_| refusal())?;
        let serving = projection
            .installed_for_correspondence(branch)
            .map_err(|_| refusal())?;
        Ok(inspect(&serving._dependencies))
    }
    pub(in crate::conditional_execution) fn projection(
        &self,
        branch: DurableSignalBranchIdentity,
    ) -> Result<Arc<BranchProjection>, D> {
        // This read holds the map only for the lookup and calls nothing while it
        // does, so first demands for different branches wait here instead of
        // refusing each other.
        let slots = self.slots.lock().map_err(|_| D::Poisoned { branch })?;
        match slots.get(&branch) {
            Some(BranchSlot::Serving { projection, .. }) => Ok(Arc::clone(projection)),
            Some(BranchSlot::Reserved { .. }) => Err(D::ForkReserved { branch }),
            Some(BranchSlot::ReadmissionRequired(original)) => Err(D::ReadmissionRequired {
                branch,
                original: *original,
            }),
            None => Err(D::UnknownBranch { branch }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use worth_foundational::facade::{
        DurableSignalOwnerIdentity, HomeIdentity, SignalOwnerSlotIdentity,
    };

    #[test]
    fn poisoned_authored_indices_refuse_lookup_without_panicking() {
        let registry = BranchRegistry::new(BTreeMap::new());
        let owner = DurableSignalOwnerIdentity::from_recorded(
            HomeIdentity::from_observed_bytes([1; 16]).unwrap(),
            SignalOwnerSlotIdentity::from_recorded(0),
        );
        let branch = DurableSignalBranchIdentity::from_recorded(owner, 0);
        let signal = worth_signal::facade::branch::signal_branch_identity("1", 0, "main").unwrap();

        assert!(catch_unwind(AssertUnwindSafe(|| {
            let _signals = registry.signals.lock().unwrap();
            panic!("poison Signal index");
        }))
        .is_err());
        assert!(matches!(
            registry.with_branch_registry(1, &signal, |_| panic!("no admitted registry")),
            Err(crate::facade::RuntimeWorldCorrespondenceAdmissionDenial::AuthoredBranchUnavailable {
                signal_graph_instance_id: 1
            })
        ));

        assert!(catch_unwind(AssertUnwindSafe(|| {
            let _slots = registry.slots.lock().unwrap();
            panic!("poison branch slots");
        }))
        .is_err());
        assert!(matches!(
            registry.projection(branch),
            Err(D::Poisoned { branch: refused }) if refused == branch
        ));
    }
}
