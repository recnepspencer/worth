//! The operation a producer runs to keep one scope's output: its decision
//! totals the set of entries its input names and keeps the scope's Length.
//! Its decision also makes the own write, if any, that the including program's
//! `own_write` module arms: an entry fact the decision's own run gathered.

use super::facts::{EntrySetFacts, FactsRecords, SetEntryFacts};
use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

use super::fixture_values::{PlanarAdjustmentResult, PlanarMutationDenial, PositiveLength};
use super::runtime_api::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, HandlerResult, OperationHandler,
    WorthQueryDecisionPlan, WorthQueryInvariantEntityIdentity, WorthQueryInvariantMutationTarget,
    WorthQueryOperationDurableCapability,
};
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation, worth_query_operation_creates,
    worth_query_operation_links, worth_query_operation_reads, worth_query_structured_value_binding,
};

use super::facts::{
    EntryFault, EntryNumber, EntryRegion, EntrySet, EntrySetKey, EntrySetMember, EntrySetWeight, EntryValueBits,
    EntryWork, SetEntry,
};
use super::*;

/// The largest set a region output's decision reads, and what one entry of
/// it may cost the decision: its membership, its five facts and its entity.
/// Bootstrap scope inspection has its own workload-derived allowance; this
/// bound declares how many entries the decision itself admits.
pub(super) const LARGEST_SET: usize = 160;
const PROJECTION_WORK_PER_ENTRY: usize = 16;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub(super) struct RegionOutputInput {
    pub(super) scope_key: String,
    /// The name of the set of entries the decision totals.
    pub(super) entries: String,
}

worth_query_structured_value_binding!(pub(super) RegionOutputInputBinding for RegionOutputInput {
    identity: "worth.query.certification.region-output-input.v1"
});
worth_query_operation!(pub(super) TotalRegionOutput for Schema: TopologyModelBinding, input RegionOutputInputBinding;
    writes [Length, EntryValueBits]
);
worth_query_operation_reads!(TotalRegionOutput =>[Body,EntrySet,EntrySetMember,SetEntry]);

worth_query_operation_creates!(TotalRegionOutput => [Body]);
worth_query_operation_links!(TotalRegionOutput => [PlanarSuccessor]);

#[path = "region_output/generated_ring.rs"]
mod generated_ring;

pub(super) struct RegionOutputBinding<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologyModelBinding> ApplicationMutationIntent<Schema> for RegionOutputInput {
    type Binding = RegionOutputBinding<Schema>;

    fn input(&self) -> &Self {
        self
    }

    fn scope_binding(&self) -> PlanarMutationScope {
        PlanarMutationScope::new(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            self.scope_key.clone(),
        )
    }
}

/// The scope's Length, which the candidate writes back unchanged, and the
/// entry an armed decision writes with the bits it writes.
pub(super) struct RegionOutputDecision<Schema> {
    length: Option<PositiveLength>,
    own_write: Option<(WorthQueryInvariantMutationTarget<Schema, SetEntry>, u64)>,
    generated_value: Option<u64>,
}

impl<Schema: TopologyModelBinding> ApplicationMutationBinding<Schema> for RegionOutputBinding<Schema> {
    type Input = RegionOutputInput;
    type InputBinding = RegionOutputInputBinding;
    type Result = PlanarAdjustmentResult;
    type ResultBinding = PlanarMutationResultBinding;
    type IdempotencyKey = u64;
    type Operation = TotalRegionOutput;
    type Decision = RegionOutputDecision<Schema>;
    type Denial = PlanarMutationDenial;
    type DenialBinding = PlanarMutationDenialBinding;
    type Output = PlanarOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<PlanarQuery>;

    const IDENTITY: &'static str = "worth.query.certification.region-output.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.certification.region-output-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.certification.region-output-command.v1";

    fn scope_field() -> BodyKey {
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey")
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}

pub(super) type Decision<'borrow, 'reader, 'runtime, Schema> =
    DecisionReader<'borrow, 'reader, 'runtime, Schema, RegionOutputBinding<Schema>>;

/// What the handler runs over the input's set inside its decision.
pub(super) type Run<Schema> = Box<
    dyn Fn(
            &mut Decision<'_, '_, '_, Schema>,
            &WorthQueryInvariantEntityIdentity<Schema, EntrySet>,
        ) -> WorthQueryDecisionPlan<Option<u64>, PlanarMutationDenial>
        + Send
        + Sync,
>;

/// Decides a region output: runs what it was installed with over the set
/// its input names, and keeps the scope's output.
pub(super) struct RegionOutputHandler<Schema: TopologyModelBinding> {
    pub(super) run: Option<Run<Schema>>,
    /// Whether the candidate creates the ring the run's value generates.
    pub(super) generated: bool,
    /// Whether the decision keeps a preserved artifact without its Length.
    pub(super) preserved: bool,
}

impl<Schema: TopologyModelBinding> RegionOutputHandler<Schema> {
    pub(super) fn running(
        run: impl Fn(
                &mut Decision<'_, '_, '_, Schema>,
                &WorthQueryInvariantEntityIdentity<Schema, EntrySet>,
            ) -> WorthQueryDecisionPlan<Option<u64>, PlanarMutationDenial>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            run: Some(Box::new(run)),
            generated: false,
            preserved: false,
        }
    }

    pub(super) fn with_generated_payload(mut self) -> Self {
        self.generated = true;
        self
    }
}

impl<Schema: TopologyModelBinding> OperationHandler<Schema, RegionOutputBinding<Schema>>
    for RegionOutputHandler<Schema>
{
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &RegionOutputInput,
        reader: &mut Decision<'_, '_, '_, Schema>,
    ) -> Result<RegionOutputDecision<Schema>, HandlerFailure<PlanarMutationDenial>> {
        let decided = (|| {
            let scope = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
                input.scope_key.clone(),
            )?;
            // A preserved artifact needs no prior-output input. Reading its
            // own Length would instead build an irrelevant self-consumption chain.
            let length = if self.preserved {
                None
            } else {
                let Some(length) = reader.field(
                    &scope,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                )?
                else {
                    return Ok(None);
                };
                Some(length)
            };
            let generated_value = None;
            let own_write = super::own_write::decide(reader)?;
            Ok(Some(RegionOutputDecision {
                length,
                own_write,
                generated_value,
            }))
        })();
        match decided {
            Ok(Some(decision)) => Ok(decision),
            Ok(None) => Err(HandlerFailure::Domain(PlanarMutationDenial::MissingCoordinate)),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn prepare_decision(
        &self,
        input: &RegionOutputInput,
        reader: &mut Decision<'_, '_, '_, Schema>,
    ) -> WorthQueryDecisionPlan<RegionOutputDecision<Schema>, PlanarMutationDenial> {
        let decided = HandlerResult::from_result(self.decide(input, reader));
        let plan = if let Some(run) = &self.run {
            let set = match reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(FactsRecords, EntrySet, EntrySetFacts, "EntrySetKey"),
                input.entries.clone(),
            ) {
                Ok(set) => set,
                Err(error) => return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(error)),
            };
            run(reader, &set)
        } else {
            WorthQueryDecisionPlan::immediate(HandlerResult::Completed(None))
        };
        plan.and_then(move |value| match decided {
            HandlerResult::Completed(mut decision) => {
                decision.generated_value = value;
                HandlerResult::Completed(decision)
            }
            HandlerResult::DomainDenied(cause) => HandlerResult::DomainDenied(cause),
            HandlerResult::ExecutionDenied(cause) => HandlerResult::ExecutionDenied(cause),
            HandlerResult::Cancelled => HandlerResult::Cancelled,
            HandlerResult::DeadlineExceeded => HandlerResult::DeadlineExceeded,
        })
    }

    fn build_candidate(
        &self,
        input: &RegionOutputInput,
        decision: RegionOutputDecision<Schema>,
        writer: &mut CandidateWriter<'_, Schema, RegionOutputBinding<Schema>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        let written = (|| {
            let scope = writer
                .resolve_entity(
                    select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
                    input.scope_key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .preserve_output::<PlanarAnchorOutput<Schema>>(&scope)
                .map_err(HandlerExecutionDenial::new)?;
            if let Some(length) = decision.length {
                writer
                    .write_field(
                        &scope,
                        select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                            TopologyRecords,
                            Body,
                            Geometry,
                            "Length",
                        ),
                        length,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            if let Some(value) = decision.generated_value.filter(|_| self.generated) {
                generated_ring::create(
                    writer,
                    &input.scope_key,
                    value,
                    decision.length.expect("generated payload reads its Length"),
                )?;
            }
            if let Some((target, bits)) = &decision.own_write {
                let entry = writer.projected_entity(target).map_err(HandlerExecutionDenial::new)?;
                writer
                    .write_field(
                        &entry,
                        select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryValueBits"),
                        *bits,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            Ok::<_, HandlerExecutionDenial>(())
        })();
        match written {
            Ok(()) => Ok(PlanarAdjustmentResult { changed_vertices: 1 }),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

/// The region output's operation. Its decision budgets are the largest
/// set's, entry by entry.
pub(super) fn declare<Schema: TopologyModelBinding>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let operation = TotalRegionOutput::reference::<Schema>();
    schema
        .operation(operation.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(operation, PROJECTION_WORK_PER_ENTRY * LARGEST_SET)
        .operation_read_entity(operation, Body::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
        )
        .operation_read_entity(operation, EntrySet::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(FactsRecords, EntrySet, EntrySetFacts, "EntrySetKey"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, EntrySet, EntrySetFacts, "EntrySetWeight"),
        )
        .operation_read_relation(operation, EntrySetMember::reference())
        .operation_read_entity(operation, SetEntry::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryNumber"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryRegion"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryValueBits"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryWork"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryFault"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(FactsRecords, SetEntry, SetEntryFacts, "EntryValueBits"),
        )
        .operation_create(operation, Body::reference())
        .operation_link(operation, PlanarSuccessor::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionX",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
        )
        .application_mutation_binding::<RegionOutputBinding<Schema>>()
}
