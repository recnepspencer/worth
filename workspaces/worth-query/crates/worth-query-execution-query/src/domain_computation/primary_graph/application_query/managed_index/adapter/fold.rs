//! Read a verified monoidal summary through the caller's original request.
use super::super::{
    index_fold::IndexRows,
    invocation::{controlled, decoded_provider, provider_result},
    source_rows::SourceImageView,
    WorthQueryManagedIndexControl as Control, WorthQueryManagedIndexProvider,
    WorthQueryManagedIndexSourceRows, WorthQueryManagedIndexStop as Stop,
    WorthQueryManagedIndexWorkDenial as Denial,
};
use super::{node_backing::ProviderNodeBacking, TypedIndexProvider};
use std::{any::Any, ops::Bound};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationManagedIndexMembership},
    application_schema::ApplicationSchema,
};

mod key_range;

pub(super) fn read<S, I, P>(
    adapter: &TypedIndexProvider<S, I, P>,
    execution: &ExecutionRequest<'_, '_>,
    image: SourceImageView<'_>,
    payload: &(dyn Any + Send + Sync),
    rows: &IndexRows<'_, S, I>,
    output: &mut dyn Any,
) -> Result<(), Denial>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    let summary = if let (Bound::Unbounded, Bound::Unbounded) = (&rows.lower, &rows.upper) {
        controlled(execution, |control| {
            let source_control = image
                .source_budget
                .map(|budget| control.under_source(budget));
            let control = source_control.as_ref().unwrap_or(control);
            let (backing, identity) = admit(adapter, payload, output, control)?;
            Ok(root(adapter, execution, backing, control)?.unwrap_or(identity))
        })?
    } else {
        decoded_provider(execution, image.bindings, |control, decode| {
            let source_control = image
                .source_budget
                .map(|budget| control.under_source(budget));
            let control = source_control.as_ref().unwrap_or(control);
            let (backing, identity) = admit(adapter, payload, output, control)?;
            let source =
                WorthQueryManagedIndexSourceRows::<S, I>::new(image, decode, control, *execution);
            let folded = key_range::KeyRangeFold::new(
                execution,
                adapter.provider.as_ref(),
                backing,
                &source,
                rows,
                control,
            )?
            .fold()?;
            source.check()?;
            Ok(folded.unwrap_or(identity))
        })?
    };
    *output
        .downcast_mut::<Option<P::Summary>>()
        .ok_or(Denial::Controlled(Stop::SummaryUnavailable))? = Some(summary);
    Ok(())
}

/// Only a checked summary tree folds, into the summary it verified, and only
/// once its provider declares the identity of the ordered merge.
fn admit<'nodes, S, I, P>(
    adapter: &TypedIndexProvider<S, I, P>,
    payload: &'nodes (dyn Any + Send + Sync),
    output: &dyn Any,
    control: &Control<'_>,
) -> Result<(&'nodes ProviderNodeBacking<S, I, P>, P::Summary), Denial>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    control.checkpoint(1)?;
    if I::MEMBERSHIP != ApplicationManagedIndexMembership::CheckedSummarySourceTree
        || !output.is::<Option<P::Summary>>()
    {
        return Err(control.refuse(Stop::SummaryUnavailable).into());
    }
    let backing = payload
        .downcast_ref::<ProviderNodeBacking<S, I, P>>()
        .filter(|backing| backing.structure.is_some())
        .ok_or_else(|| control.refuse(Stop::SourceStructureUnavailable))?;
    let identity = adapter
        .provider
        .fold_identity()
        .ok_or_else(|| control.refuse(Stop::SummaryUnavailable))?;
    Ok((backing, identity))
}

fn root<S, I, P>(
    adapter: &TypedIndexProvider<S, I, P>,
    execution: &ExecutionRequest<'_, '_>,
    backing: &ProviderNodeBacking<S, I, P>,
    control: &Control<'_>,
) -> Result<Option<P::Summary>, Denial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    backing
        .nodes
        .root()
        .map(|root| {
            let node = backing.nodes.get(root, control)?;
            provider_result(
                execution,
                control,
                adapter.provider.node_summary(node, control),
            )
            .cloned()
        })
        .transpose()
}
