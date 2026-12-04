//! Actual operation admission around the shared physical whole-cohort collector.
use super::*;
use crate::domain_computation::primary_graph::{
    component_selection::acquisition::{self, CohortSourceCapture, ComponentAcquisitionReader},
    root_path_selection::RootPathSelection,
};
use worth_query_execution_contracts::facade::RootPathOrientation;
impl<
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        const MUTABLE: bool,
    > WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    pub(crate) fn collect_component_selection(
        &mut self,
        scope: &WorthQueryOperationComponentReadScope,
        layout: &ComponentSetBinding,
        root: EntityId,
        member: Option<EntityId>,
        pin: &RelationalPinnedRead<()>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
        subject: &str,
        allocation: &Arc<
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
        >,
    ) -> Result<(Vec<Arc<AggregateObservation>>, Vec<SourceFacts>), Denial> {
        let execution = *self.reader.execution;
        let mut reader = OperationComponentAcquisition::<Schema, Operation, MUTABLE> {
            reader: self,
            allocation: Arc::clone(allocation),
            scope,
            layout,
            pin,
            subject,
        };
        let answer = acquisition::acquire(
            &mut reader,
            &execution,
            allocation,
            root,
            member,
            CohortSourceCapture::SelectionOnly,
            context,
        )?;
        answer
            .into_operation_parts(&execution)
            .map_err(|cause| reader.native_denial(cause))
    }
}
struct OperationComponentAcquisition<
    'frame,
    'reader,
    'runtime,
    Schema,
    Operation,
    const MUTABLE: bool,
> {
    allocation: Arc<crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation>,
    reader: &'frame mut WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        MUTABLE,
    >,
    scope: &'frame WorthQueryOperationComponentReadScope,
    layout: &'frame ComponentSetBinding,
    pin: &'frame RelationalPinnedRead<()>,
    subject: &'frame str,
}
impl<
        Schema: ApplicationSchema,
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        const MUTABLE: bool,
    > ComponentAcquisitionReader
    for OperationComponentAcquisition<'_, '_, '_, Schema, Operation, MUTABLE>
{
    type Error = Denial;
    fn paths(
        &mut self,
        start: EntityId,
        orientation: RootPathOrientation,
        capture: bool,
    ) -> Result<RootPathSelection, Denial> {
        self.reader.select_component_paths(
            self.scope,
            start,
            orientation,
            capture,
            self.pin,
            self.subject,
            &self.allocation,
        )
    }
    fn aggregate(&mut self, member: EntityId) -> Result<Arc<AggregateObservation>, Denial> {
        crate::domain_computation::primary_graph::component_selection::storage::aggregate::<EntityId>(
            self.reader.reader.execution, &self.allocation, self.subject,
        ).map_err(|cause| self.native_denial(cause))?;
        self.reader.reader.read_aggregate_identity(
            self.layout.member_kind,
            AggregateSelection::ComponentDefinition(self.layout.definition),
            member,
            self.subject,
            Some(&self.allocation),
        )
    }
    fn observe_cohort(
        &mut self,
        body: &AggregateObservation,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<SourceFacts, Denial> {
        self.reader
            .reader
            .admit_aggregate_entities(body, context, self.subject)?;
        acquisition::observe_coupling(
            self.reader.reader.execution,
            &self.allocation,
            body,
            context,
        )
        .map_err(|stop| self.reader.component_source_denial(stop, self.subject))
    }

    fn native_denial(
        &mut self,
        cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
    ) -> Denial {
        self.reader.reader.walk_stop(cause, self.subject)
    }
    fn outside_scope(&self) -> Denial {
        Denial::new(Kind::ComponentOutsideScope, self.subject)
    }
}
