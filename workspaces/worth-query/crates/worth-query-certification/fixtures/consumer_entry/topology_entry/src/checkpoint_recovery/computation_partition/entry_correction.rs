//! A value correction retains the exact value its inverse restores.

pub(crate) mod capability;
pub(super) mod program_adoption;
pub(crate) mod recorded;
use super::{
    facts::{BodyEntrySet, EntryNumber, EntrySet, EntrySetMember, EntryValueBits, SetEntry},
    *,
};
use std::marker::PhantomData;
use worth_query_consumer_values::PlanarAdjustmentResult;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation,
    worth_query_operation_reads, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EntryCorrection {
    pub(super) scope_key: String,
    pub(super) entry: u64,
    pub(super) mask: u64,
    /// A derived inverse admits only the source's recorded after-image.
    pub(super) expected: Option<u64>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EntryCorrectionDenial {
    MissingValue,
    CurrentValueChanged,
    OutsideScope,
}
worth_query_structured_value_binding!(pub EntryCorrectionDenialBinding for EntryCorrectionDenial {
    identity: "worth.query.certification.entry-correction-denial.v1"
});
worth_query_structured_value_binding!(pub EntryCorrectionInput for EntryCorrection {
    identity: "worth.query.certification.entry-correction-input.v1"
});
worth_query_operation!(pub CorrectEntryValue for Schema: TopologySchemaBinding, input EntryCorrectionInput;
    writes [EntryValueBits]
);
worth_query_operation_reads!(CorrectEntryValue =>[Body,BodyEntrySet,EntrySet,EntrySetMember,SetEntry]);

pub struct EntryCorrectionBinding<Schema>(PhantomData<fn() -> Schema>);
impl<Schema: TopologySchemaBinding> ApplicationMutationIntent<Schema> for EntryCorrection {
    type Binding = EntryCorrectionBinding<Schema>;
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
impl<Schema: TopologySchemaBinding> ApplicationMutationBinding<Schema>
    for EntryCorrectionBinding<Schema>
{
    type Input = EntryCorrection;
    type InputBinding = EntryCorrectionInput;
    type Result = PlanarAdjustmentResult;
    type ResultBinding = PlanarMutationResultBinding;
    type IdempotencyKey = u64;
    type Operation = CorrectEntryValue;
    type Decision = (WorthQueryInvariantMutationTarget<Schema, SetEntry>, u64);
    type Denial = EntryCorrectionDenial;
    type DenialBinding = EntryCorrectionDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "worth.query.certification.entry-correction.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.certification.entry-correction-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.entry-correction-command.v1";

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
pub(super) struct EntryCorrectionHandler;
impl<Schema: TopologySchemaBinding> OperationHandler<Schema, EntryCorrectionBinding<Schema>>
    for EntryCorrectionHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &EntryCorrection,
        reader: &mut DecisionReader<'_, '_, '_, Schema, EntryCorrectionBinding<Schema>>,
    ) -> Result<
        <EntryCorrectionBinding<Schema> as ApplicationMutationBinding<Schema>>::Decision,
        HandlerFailure<EntryCorrectionDenial>,
    > {
        let decision = (|| {
            let scope = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;
            let entry = reader.resolve_entity(
                select_field::<_, _, _, u64, _, _>(
                    super::facts::FactsRecords,
                    SetEntry,
                    super::facts::SetEntryFacts,
                    "EntryNumber",
                ),
                input.entry,
            )?;
            let mut belongs = false;
            for owned in reader
                .relations_from(BodyEntrySet::reference(), &scope)
                .map_err(HandlerExecutionDenial::new)?
            {
                for member in reader
                    .relations_from(EntrySetMember::reference(), &owned.into_to())
                    .map_err(HandlerExecutionDenial::new)?
                {
                    belongs |= member.into_to().entity_id() == entry.entity_id();
                }
            }
            if !belongs {
                return Ok(None);
            }
            let value = reader.field(
                &entry,
                select_field::<_, _, _, u64, _, _>(
                    super::facts::FactsRecords,
                    SetEntry,
                    super::facts::SetEntryFacts,
                    "EntryValueBits",
                ),
            )?;
            reader
                .mutation_target(&entry)
                .map(|target| Some((target, value)))
        })();
        match decision {
            Ok(Some((_, Some(value))))
                if input.expected.is_some_and(|expected| expected != value) =>
            {
                Err(HandlerFailure::Domain(
                    EntryCorrectionDenial::CurrentValueChanged,
                ))
            }
            Ok(Some((target, Some(value)))) => Ok((target, value)),
            Ok(Some((_, None))) => Err(HandlerFailure::Domain(EntryCorrectionDenial::MissingValue)),
            Ok(None) => Err(HandlerFailure::Domain(EntryCorrectionDenial::OutsideScope)),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }

    fn build_candidate(
        &self,
        input: &EntryCorrection,
        decision: <EntryCorrectionBinding<Schema> as ApplicationMutationBinding<Schema>>::Decision,
        writer: &mut CandidateWriter<'_, Schema, EntryCorrectionBinding<Schema>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<EntryCorrectionDenial>> {
        let result = writer
            .projected_entity(&decision.0)
            .map_err(HandlerExecutionDenial::new)
            .and_then(|entity| {
                writer
                    .write_field(
                        &entity,
                        select_field::<_, _, _, u64, _, _>(
                            super::facts::FactsRecords,
                            SetEntry,
                            super::facts::SetEntryFacts,
                            "EntryValueBits",
                        ),
                        decision.1 ^ input.mask,
                    )
                    .map_err(HandlerExecutionDenial::new)
            });
        match result {
            Ok(()) => Ok(PlanarAdjustmentResult {
                changed_vertices: 1,
            }),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }
}
pub(super) fn declare<Schema: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    capability::declare(schema)
}

impl<Schema: TopologySchemaBinding> ApplicationDeclaredOperation<Schema> for CorrectEntryValue {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        let operation = Self::reference();
        schema
            .operation_projection_work_budget(operation, 4096)
            .operation_read_entity(operation, Body::reference())
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
            )
            .operation_read_relation(operation, BodyEntrySet::reference())
            .operation_read_entity(operation, EntrySet::reference())
            .operation_read_relation(operation, EntrySetMember::reference())
            .operation_expected_fact(
                operation,
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
            )
            .operation_read_entity(operation, SetEntry::reference())
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(
                    super::facts::FactsRecords,
                    SetEntry,
                    super::facts::SetEntryFacts,
                    "EntryNumber",
                ),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(
                    super::facts::FactsRecords,
                    SetEntry,
                    super::facts::SetEntryFacts,
                    "EntryValueBits",
                ),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(
                    super::facts::FactsRecords,
                    SetEntry,
                    super::facts::SetEntryFacts,
                    "EntryValueBits",
                ),
            )
    }
}

/// Every declaring program installs the capability-admitted correction handler.
pub(super) fn configure<Schema: TopologySchemaBinding>(
    setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
) -> Result<(), primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
    setup.handler::<EntryCorrectionBinding<Schema>, _>(EntryCorrectionHandler)
}

impl<Schema: TopologySchemaBinding> ApplicationCapabilityMutationBinding<Schema>
    for EntryCorrectionBinding<Schema>
{
    type Capability = capability::CorrectEntryCapability<Schema>;
}
impl<Schema: TopologySchemaBinding> ApplicationMutationAdmissionBinding<Schema>
    for EntryCorrectionBinding<Schema>
{
    type Admission = ApplicationCapabilityAdmission<capability::CorrectEntryCapability<Schema>>;
}
