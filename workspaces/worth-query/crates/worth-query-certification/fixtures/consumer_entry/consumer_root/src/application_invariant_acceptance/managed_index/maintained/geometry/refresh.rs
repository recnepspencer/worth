//! Authored scope metadata edit consumes genuine retained box Source expectations.
use super::super::{bounds, schema::*};
use super::query;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_query::*, application_schema::*, *,
};
use worth_query_host::facade::primary_graph::*;
#[derive(Clone, Debug, serde::Serialize)]
pub struct Refresh {
    pub directory: String,
    pub note: String,
    pub probe: bounds::Coordinates,
}
#[derive(Debug)]
pub struct Refreshed;
#[derive(Debug)]
pub enum Denial {}
worth_query_structured_value_binding!(pub InputBinding for Refresh { identity: "managed-geometry.refresh.input.v2" });
worth_query_structured_value_binding!(pub ResultBinding for Refreshed { identity: "managed-geometry.refresh.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "managed-geometry.refresh.denial.v1" });
worth_query_operation!(pub RefreshDirectory for Catalog, input InputBinding;
    writes [DirectoryNote]
);
worth_query_operation_reads!(RefreshDirectory => [Directory]);

pub struct Binding;
impl ApplicationMutationAdmissionBinding<Catalog> for Binding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<Catalog> for Binding {
    type Input = Refresh;
    type InputBinding = InputBinding;
    type Result = Refreshed;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = RefreshDirectory;
    type Decision = WorthQueryInvariantMutationTarget<Catalog, Directory>;
    type Denial = Denial;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<DirectoryIdentity>;
    type PrincipalBinding = CatalogPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<query::BoxQuery>;
    const IDENTITY: &'static str = "managed-geometry.refresh-directory.binding.v1";
    const HANDLER_IDENTITY: &'static str = "managed-geometry.refresh-directory.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "managed-geometry.refresh-directory.key.v1";
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Catalog,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Program;
    fn scope_field() -> DirectoryIdentity {
        select_field::<_, _, _, String, _, _>(
            CatalogRecords,
            Directory,
            DirectoryFacts,
            "DirectoryIdentity",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Catalog,
        CatalogPrincipal,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        CatalogPrincipal::reference()
    }
    fn expected_source_parameters(
        input: &Refresh,
    ) -> Result<Option<ApplicationQueryParameterSet<query::BoxQuery>>, ApplicationValueEncodeDenial>
    {
        Ok(Some(<query::FindBoxes as ApplicationQueryIntent<
            Catalog,
        >>::parameters(&query::FindBoxes {
            directory: input.directory.clone(),
            probe: input.probe,
        })))
    }
}
impl ApplicationMutationIntent<Catalog> for Refresh {
    type Binding = Binding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> <Binding as ApplicationMutationBinding<Catalog>>::ScopeBinding {
        ApplicationMutationFieldScope::new(
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
            self.directory.clone(),
        )
    }
}

pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        input: &Refresh,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Directory>, HandlerFailure<Denial>> {
        let result = (|| {
            let directory = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                input.directory.clone(),
            )?;
            reader
                .reader()
                .require_decision_entity(&directory, Directory::reference())
                .map_err(HandlerExecutionDenial::new)?;
            reader.field(
                &directory,
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryNote",
                ),
            )?;
            reader.mutation_target(&directory)
        })();
        match result {
            Ok(value) => Ok(value),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Refresh,
        target: WorthQueryInvariantMutationTarget<Catalog, Directory>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Refreshed, HandlerFailure<Denial>> {
        let result = (|| {
            let directory = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &directory,
                    select_field::<_, _, _, String, _, _>(
                        CatalogRecords,
                        Directory,
                        DirectoryFacts,
                        "DirectoryNote",
                    ),
                    input.note.clone(),
                )
                .map_err(HandlerExecutionDenial::new)
        })();
        match result {
            Ok(()) => Ok(Refreshed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let op = RefreshDirectory::reference();
    catalog_authorization::require_editor(schema, op, Directory::reference())
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 32)
        .operation_read_entity(op, Directory::reference())
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryNote",
            ),
        )
        .operation_write(
            op,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryNote",
            ),
        )
        .application_mutation_binding::<Binding>()
}
