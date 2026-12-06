//! Fold the exact complete Source this request's fresh READ admits.
use super::*;
use crate::domain_computation::primary_graph::application_query::managed_index::index_fold::{
    AdmittedOrderedIndexFold, IndexRootWitness, IndexRows, WorthQueryManagedIndexFold,
};

/// A fold and the whole Source condition it depends on.
pub struct MaintainedFold<Summary> {
    pub fold: AdmittedOrderedIndexFold<Summary>,
    pub source: Arc<ManagedSourceRead>,
}

#[allow(clippy::too_many_arguments)]
pub fn fold<S, I>(
    execution: &ExecutionRequest<'_, '_>,
    application: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<S>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &WorthQueryManagedGraphWorkSession,
    request: &WorthQueryRequestScope,
    association: &WorthQueryInstalledManagedIndexParent,
    selector: &WorthQueryObservedScopeSelector,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    parameters: &Parameters,
    rows: &IndexRows<'_, S, I>,
    allocation: &Arc<SourceFactsAllocation>,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<MaintainedFold<I::Summary>, Denial>
where
    S: ApplicationSchema + 'static,
    I: WorthQueryManagedIndexFold<S>,
{
    let (source, material, authorization) = read_source::<S, I>(
        execution,
        access,
        parent,
        association,
        selector,
        adapter,
        allocation,
        None,
        native,
    )?;
    let (IndexSource::Shared(observation), Some(authorization)) = (material, authorization) else {
        return Err(Denial::ForeignAssociation);
    };
    let witness = IndexRootWitness::<S, I>::admit(observation.payload().as_ref())
        .filter(|witness| witness.root().is_installed_by(adapter))
        .ok_or(Denial::ForeignAssociation)?;
    let purpose = purpose::start(
        execution,
        application,
        parent,
        request,
        association,
        source,
        allocation,
    )?;
    let (fold, callback) = purpose
        .call(|actual| witness.fold(actual, None, rows))
        .map_err(Denial::Session)?
        .map_err(Denial::Work)?;
    purpose.complete(callback).map_err(Denial::Session)?;
    // A fold reads every row, so it depends on the whole Source, not on the
    // realized footprint of one probe.
    MaterialCompletion::new(execution, allocation).arc::<ManagedSourceRead>()?;
    let source = Arc::new(ManagedSourceRead::new(
        *association
            .access_contract()
            .graph_obligations()
            .identity()
            .bytes(),
        selector.subject(),
        observation,
        Arc::clone(allocation),
        None,
        *parameters.identity().bytes(),
        authorization,
    ));
    Ok(MaintainedFold { fold, source })
}
