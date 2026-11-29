//! A candidate read reborrows the actual observation and original request each time.
mod projection;
use super::{
    invocation::decoded_provider, source::service::ManagedSourceRoot,
    WorthQueryManagedIndexProbeValue,
};
use crate::domain_computation::primary_graph::application_query::{
    disclosure::WorthQueryApplicationQueryGovernance, WorthQueryApplicationProjection,
    WorthQueryApplicationProjectionRow,
};
use worth_query_declaration::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationQueryBinding},
    application_schema::{ApplicationScalarValueBinding, ApplicationSchema},
};
use worth_relational::facade::runtime::{
    CustomInvariantReadBudget, ManagedIndexSourcePreparationDenial as NativeDenial,
    ManagedIndexSourceRead,
};

/// The prepared fold root and budget from the same applied invariant invocation.
struct CandidateAppliedFoldLoan<'a> {
    root: &'a (dyn std::any::Any + Send + Sync),
    budget: CustomInvariantReadBudget<'a>,
}

impl<'a> CandidateAppliedFoldLoan<'a> {
    fn borrow(source: &'a ManagedIndexSourceRead<'_>) -> Result<Self, NativeDenial> {
        Ok(Self {
            root: source.proposed_root()?,
            budget: source.read_budget(),
        })
    }
}

pub use worth_query_execution_lineage::facade::primary_graph::application_query::managed_index::invariant_read::{
    ManagedSourceValue, ReadPosture, WorthQueryManagedIndexInvariantDenial,
};

/// Independently admitted summary of the actual committed or proposed Source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmittedOrderedIndexFold<Summary> {
    summary: Summary,
}

impl<Summary> AdmittedOrderedIndexFold<Summary> {
    pub const fn summary(&self) -> &Summary {
        &self.summary
    }

    pub fn into_summary(self) -> Summary {
        self.summary
    }
}

pub fn fold<S, I, Summary>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    source: &ManagedIndexSourceRead<'_>,
    posture: ReadPosture,
) -> Result<AdmittedOrderedIndexFold<Summary>, WorthQueryManagedIndexInvariantDenial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    Summary: Copy + Eq + Send + Sync + 'static,
{
    use super::{WorthQueryManagedIndexStop as Stop, WorthQueryManagedIndexWorkDenial};
    use WorthQueryManagedIndexInvariantDenial as Denial;
    let candidate;
    let committed_budget;
    let (payload, budget) = match posture {
        ReadPosture::Committed => {
            committed_budget = source.read_budget();
            (source.committed_root()?, &committed_budget)
        }
        ReadPosture::Proposed => {
            candidate = CandidateAppliedFoldLoan::borrow(source)?;
            (candidate.root, &candidate.budget)
        }
    };
    let root = payload
        .downcast_ref::<ManagedSourceRoot<S, I>>()
        .ok_or(NativeDenial::ForeignSource)?;
    let mut summary = None::<Summary>;
    root.adapter
        .fold(execution, root.nodes.as_ref(), Some(budget), &mut summary)
        .map_err(Denial::Provider)?;
    let summary = summary.ok_or(Denial::Provider(
        WorthQueryManagedIndexWorkDenial::Controlled(Stop::SummaryUnavailable),
    ))?;
    Ok(AdmittedOrderedIndexFold { summary })
}

pub fn query<S, I>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    source: &ManagedIndexSourceRead<'_>,
    program: &worth_relational::facade::runtime::ManagedIndexSourceProgram,
    posture: ReadPosture,
    match_posture: worth_query_declaration::facade::application_query::ApplicationManagedIndexMatchPosture,
    probe: &WorthQueryManagedIndexProbeValue<S, I>,
) -> Result<Vec<ManagedSourceValue<S, I>>, WorthQueryManagedIndexInvariantDenial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    ManagedSourceValue<S, I>:
        WorthQueryApplicationProjection<S, <I::SourceBinding as ApplicationQueryBinding<S>>::Query>,
{
    use WorthQueryManagedIndexInvariantDenial as Denial;
    let payload = match posture {
        ReadPosture::Committed => source.committed_root()?,
        ReadPosture::Proposed => source.proposed_root()?,
    };
    let root = payload
        .downcast_ref::<ManagedSourceRoot<S, I>>()
        .ok_or(NativeDenial::ForeignSource)?;
    let rows = match posture {
        ReadPosture::Committed => source.committed()?,
        ReadPosture::Proposed => source.proposed(),
    };
    let budget = source.read_budget();
    let probe = I::ProbeBinding::encode(probe).map_err(Denial::Probe)?;
    let frame = crate::domain_computation::primary_graph::access_strategy::coverage::CoverageFrame::invariant(
        root.rows.view(&root.bindings, Some(&budget)), &root.nodes, root, &probe, source, posture, match_posture,
    );
    let selection = root
        .adapter
        .candidates(execution, frame)
        .map_err(Denial::Provider)?;
    let selected = super::invocation::controlled(execution, |control| {
        let control = control.under_source(&budget);
        selection.receive(frame, root.adapter.coverage_authority(), true, &control)
    })
    .map_err(Denial::Provider)?;
    projection::read::<S, I>(execution, source, program, root, &rows, selected)
}
