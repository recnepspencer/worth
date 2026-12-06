//! Index material for an exact authorized truth and security pair.
use super::*;
use crate::domain_computation::primary_graph::application_query::row_audience::RowAudience;
use worth_execution::ExecutionRequest;
use worth_relational::facade::snapshots::SnapshotHandle;

pub(in crate::domain_computation::primary_graph::application_query::managed_index) struct AudienceIndexImage
{
    pub rows: super::super::source::occurrences::PersistentSourceRows,
    pub nodes: super::super::source::service::Payload,
    truth: SnapshotHandle,
    audience: RowAudience,
    _allocation: Arc<SourceFactsAllocation>,
}

impl AudienceIndexImage {
    pub fn retain(
        execution: &ExecutionRequest<'_, '_>,
        allocation: &Arc<SourceFactsAllocation>,
        rows: super::super::source::occurrences::PersistentSourceRows,
        nodes: super::super::source::service::Payload,
        truth: &SnapshotHandle,
        audience: &RowAudience,
    ) -> Result<Arc<Self>, RelationalExecutionDenialCause> {
        MaterialCompletion::new(execution, allocation).arc::<Self>()?;
        let bytes = audience.retained_clone_bytes()?;
        MaterialCompletion::new(execution, allocation).work(bytes)?;
        allocation.claim(execution, bytes)?;
        Ok(Arc::new(Self {
            rows,
            nodes,
            truth: truth.clone(),
            audience: audience.clone(),
            _allocation: Arc::clone(allocation),
        }))
    }

    fn matches(&self, snapshot: &SnapshotHandle, audience: &RowAudience) -> bool {
        self.truth.runtime_instance_id() == snapshot.runtime_instance_id()
            && self.truth.branch_id() == snapshot.branch_id()
            && self.truth.version_id() == snapshot.version_id()
            && audience.shares_scope_facts(&self.audience)
    }
}

impl<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>> ManagedIndexState<S, I> {
    pub(in crate::domain_computation::primary_graph::application_query::managed_index) fn audience_image(
        &self,
        truth: &SnapshotHandle,
        audience: &RowAudience,
    ) -> Option<Arc<AudienceIndexImage>> {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match retained.root.as_ref() {
            Some(RetainedIndexImage::Audience(image)) if image.matches(truth, audience) => {
                Some(Arc::clone(image))
            }
            _ => None,
        }
    }

    pub(in crate::domain_computation::primary_graph::application_query::managed_index) fn attach_audience(
        &self,
        image: Arc<AudienceIndexImage>,
    ) -> Result<(), WorthQueryManagedIndexLifecycleDenial> {
        use WorthQueryManagedIndexLifecycle as Status;
        use WorthQueryManagedIndexLifecycleDenial as Denial;
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match retained.status {
            Status::Disposed => return Err(Denial::Disposed),
            Status::Created => {}
            Status::Ready if matches!(retained.root, Some(RetainedIndexImage::Audience(_))) => {}
            _ => return Err(Denial::NotReady),
        }
        let old = retained.root.replace(RetainedIndexImage::Audience(image));
        retained.status = Status::Ready;
        drop(retained);
        drop(old);
        Ok(())
    }
}
