//! Checked cache transitions; ready roots and callbacks never drop under its lock.
use super::*;
use crate::domain_computation::provider_session::WorthQueryManagedIndexSelectionProof;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryManagedIndexLifecycle as Status;
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use WorthQueryManagedIndexLifecycleDenial as Denial;

/// Atomic outcome of `ensure_index_ready` claiming a registration under its lock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnsureReadyClaim {
    AlreadyReady,
    BuildClaimed(u64),
}

fn decide_ensure_ready_claim(status: Status, epoch: u64) -> Result<EnsureReadyClaim, Denial> {
    match status {
        Status::Ready => Ok(EnsureReadyClaim::AlreadyReady),
        Status::Created => epoch
            .checked_add(1)
            .map(EnsureReadyClaim::BuildClaimed)
            .ok_or(Denial::EpochExhausted),
        Status::Rebuilding => Err(Denial::BuildInProgress),
        Status::Disposed => Err(Denial::Disposed),
        Status::Evicted | Status::Failed => Err(Denial::NotReady),
    }
}

impl<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>> ManagedIndexState<S, I> {
    fn check_build_context(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, S>,
    ) -> Result<(), Denial> {
        execution
            .consult()
            .map_err(|cause| Denial::Execution(cause.into()))?;
        if selected.application().authority_identity() != self.runtime
            || selected.product().observation().lifecycle_incarnation() != self.incarnation
            || !self
                .adapter
                .installed()
                .is_installed_in(selected.application().installed_schema())
        {
            return Err(Denial::ForeignAssociation);
        }
        Ok(())
    }

    pub fn holds_ready(&self, epoch: u64, root: &Arc<ReadyIndex<S, I>>) -> bool {
        let matches = {
            let state = self
                .retained
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.status == Status::Ready
            && state.epoch == epoch
            && state
                .root
                .as_ref()
                .is_some_and(|actual| matches!(actual, RetainedIndexImage::Completed(actual) if Arc::ptr_eq(actual, root)))
        };
        matches && root.cache.payload().is_some()
    }

    /// Atomically checks readiness under the retention lock and claims a cold
    /// build ONLY from `Created`. Returns `AlreadyReady` for `Ready`, refuses
    /// `Evicted`/`Failed` with `NotReady`, `Rebuilding` with `BuildInProgress`,
    /// and `Disposed` with `Disposed`.
    pub fn claim_ready_or_begin_created_build(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, S>,
    ) -> Result<EnsureReadyClaim, Denial> {
        self.check_build_context(execution, selected)?;
        let mut state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match decide_ensure_ready_claim(state.status, state.epoch)? {
            EnsureReadyClaim::AlreadyReady => Ok(EnsureReadyClaim::AlreadyReady),
            EnsureReadyClaim::BuildClaimed(epoch) => {
                state.epoch = epoch;
                state.current = selected.product().selected_commit().clone();
                state.status = Status::Rebuilding;
                let old = state.root.take();
                drop(state);
                if let Some(old) = old {
                    old.retire();
                }
                Ok(EnsureReadyClaim::BuildClaimed(epoch))
            }
        }
    }

    pub fn begin_build(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected: &WorthQuerySelectedProductOperation<'_, S>,
    ) -> Result<u64, Denial> {
        self.check_build_context(execution, selected)?;
        let mut state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status == Status::Disposed {
            return Err(Denial::Disposed);
        }
        if state.status == Status::Rebuilding {
            return Err(Denial::BuildInProgress);
        }
        let epoch = state.epoch.checked_add(1).ok_or(Denial::EpochExhausted)?;
        state.epoch = epoch;
        // Explicit cold rebuild binds the genuinely fresh selected occurrence;
        // no old Source completion or cached node is reinterpreted as current.
        state.current = selected.product().selected_commit().clone();
        state.status = Status::Rebuilding;
        let old = state.root.take();
        drop(state);
        if let Some(old) = old {
            old.retire();
        }
        Ok(epoch)
    }

    pub fn finish_build(
        &self,
        epoch: u64,
        root: Arc<ReadyIndex<S, I>>,
        proof: &WorthQueryManagedIndexSelectionProof<'_, '_, '_, WorthQueryPrimaryGraphLayout>,
        parent: &WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
        request: &WorthQueryRequestScope,
    ) -> Result<(), Denial> {
        proof.consult().map_err(Denial::Session)?;
        if !proof.admits(parent, request, &self.association, &root.source.terminal)
            || !root
                .source
                .installed
                .same_installation(self.adapter.installed())
            || root.source.terminal.runtime() != self.runtime
            || root.source.terminal.principal() != self.principal
            || root.source.terminal.scope() != self.scope
        {
            return Err(Denial::ForeignAssociation);
        }
        let super::super::super::WorthQueryApplicationBasisSelectionIdentity::Product(product) =
            root.source.terminal.basis().selection()
        else {
            return Err(Denial::ForeignAssociation);
        };
        let mut state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status == Status::Disposed {
            return Err(Denial::Disposed);
        }
        if state.epoch != epoch
            || state.status != Status::Rebuilding
            || product.lifecycle_incarnation() != self.incarnation
            || product.selected_commit() != &state.current
        {
            return Err(Denial::StaleImage);
        }
        let old = state.root.replace(RetainedIndexImage::Completed(root));
        state.status = Status::Ready;
        drop(state);
        if let Some(old) = old {
            old.retire();
        }
        Ok(())
    }

    pub fn failed(&self, epoch: u64) {
        let mut state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.epoch == epoch && state.status == Status::Rebuilding {
            state.status = Status::Failed;
        }
    }

    pub fn ready(&self) -> Result<(u64, Arc<ReadyIndex<S, I>>), Denial> {
        let state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status == Status::Disposed {
            return Err(Denial::Disposed);
        }
        if state.status != Status::Ready {
            return Err(Denial::NotReady);
        }
        match state.root.as_ref() {
            Some(RetainedIndexImage::Completed(root)) => Ok((state.epoch, Arc::clone(root))),
            _ => Err(Denial::NotReady),
        }
    }

    pub fn evict(&self) -> Result<(), Denial> {
        let mut state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status == Status::Disposed {
            return Err(Denial::Disposed);
        }
        if matches!(state.root, Some(RetainedIndexImage::Maintained { .. })) {
            return Err(Denial::InvariantOwned);
        }
        let next = state.epoch.checked_add(1);
        let old = state.root.take();
        state.status = if next.is_some() {
            Status::Evicted
        } else {
            Status::Disposed
        };
        if let Some(next) = next {
            state.epoch = next;
        }
        drop(state);
        if let Some(old) = old {
            old.retire();
        }
        next.map(|_| ()).ok_or(Denial::EpochExhausted)
    }

    pub fn close(&self) {
        let mut state = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.status = Status::Disposed;
        // Terminal disposal is irreversible even when the epoch cannot advance.
        if let Some(next) = state.epoch.checked_add(1) {
            state.epoch = next;
        }
        let old = state.root.take();
        drop(state);
        if let Some(old) = old {
            old.retire();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_ready_claim_only_builds_from_created_and_refuses_other_non_ready_states() {
        assert_eq!(
            decide_ensure_ready_claim(Status::Created, 0).unwrap(),
            EnsureReadyClaim::BuildClaimed(1)
        );
        assert_eq!(
            decide_ensure_ready_claim(Status::Ready, 4).unwrap(),
            EnsureReadyClaim::AlreadyReady
        );
        assert!(matches!(
            decide_ensure_ready_claim(Status::Evicted, 4),
            Err(Denial::NotReady)
        ));
        assert!(matches!(
            decide_ensure_ready_claim(Status::Failed, 4),
            Err(Denial::NotReady)
        ));
        assert!(matches!(
            decide_ensure_ready_claim(Status::Rebuilding, 4),
            Err(Denial::BuildInProgress)
        ));
        assert!(matches!(
            decide_ensure_ready_claim(Status::Disposed, 4),
            Err(Denial::Disposed)
        ));
        assert!(matches!(
            decide_ensure_ready_claim(Status::Created, u64::MAX),
            Err(Denial::EpochExhausted)
        ));
    }
}
