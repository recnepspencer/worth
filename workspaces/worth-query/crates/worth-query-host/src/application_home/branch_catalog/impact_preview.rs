//! Which declared queries and derived outputs a merge can change, and the
//! disclosed changes that do, under the same disclosure as a scoped preview.

use worth_query_declaration::facade::{
    application_query::{ApplicationQueryBinding, ApplicationQueryIntent},
    application_schema::ApplicationStructuredValueBinding,
};
use worth_query_execution::facade::application_home_integration::merge_impact;
use worth_query_execution::facade::branch_merge::{
    WorthQueryBranchMergeDenial, WorthQueryDisclosureScope, WorthQueryImpactReads,
    WorthQueryMergeImpact, WorthQueryPreviewOutcome,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryPrimaryGraphApplicationRuntime,
};

use super::decision::operate;
use super::{BranchDenial, RefSpec};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

pub(super) type ImpactReads<Schema> =
    fn(
        &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<WorthQueryImpactReads, WorthQueryBranchMergeDenial>;

/// A declared query an impact preview asks about.
pub struct MergeImpactQuery<Schema> {
    reads: ImpactReads<Schema>,
}

impl<Schema: worth_query_declaration::facade::application_schema::ApplicationSchema>
    MergeImpactQuery<Schema>
{
    pub fn of<Intent: ApplicationQueryIntent<Schema>>() -> Self
    where
        <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as
            ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, <Intent::Binding as ApplicationQueryBinding<Schema>>::Query>,
{
        Self {
            reads: WorthQueryImpactReads::query::<Schema, Intent::Binding>,
        }
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Which of `queries`, and which outputs the program derives again after a
    /// merge, merging `from` into `into` can change, each with the changes of
    /// `scope` it reads. It is decided from what [`Self::preview_merge_within`]
    /// shows and from the installed declarations alone, so records outside the
    /// scope, or beyond the principal's reach, change nothing of it.
    /// Pass `None` to request full-product disclosure, including naming and workflows.
    pub fn preview_merge_impact<'scope>(
        &self,
        scope: impl Into<Option<&'scope WorthQueryDisclosureScope<P::Schema>>>,
        into: &RefSpec,
        from: &RefSpec,
        queries: &[MergeImpactQuery<P::Schema>],
    ) -> Result<WorthQueryMergeImpact, BranchDenial> {
        let outputs = P::merge_recomputation().impact_reads();
        operate(self.session, |operation| {
            let disclosed = match scope.into() {
                Some(scope) => operation.admit_scope(scope)?,
                None => operation.admit_reading()?,
            };
            let read = |asked: &ImpactReads<P::Schema>| asked(operation.graph);
            let outputs = (outputs.iter().map(read).collect::<Result<Vec<_>, _>>())
                .map_err(BranchDenial::Merge)?;
            let queries = (queries.iter().map(|asked| read(&asked.reads)))
                .collect::<Result<Vec<_>, _>>()
                .map_err(BranchDenial::Merge)?;
            let heads = (
                operation.observe_named(into)?,
                operation.observe_named(from)?,
            );
            let disclosed = operation.within_reach(disclosed, (&heads.0, &heads.1))?;
            let whole = disclosed.is_whole();
            Ok(match operation.preview(&disclosed, &heads)? {
                WorthQueryPreviewOutcome::AlreadyCurrent => {
                    WorthQueryMergeImpact::unchanged(!whole)
                }
                WorthQueryPreviewOutcome::Preview(preview) => {
                    merge_impact(&preview, &outputs, &queries)
                }
            })
        })
    }
}
