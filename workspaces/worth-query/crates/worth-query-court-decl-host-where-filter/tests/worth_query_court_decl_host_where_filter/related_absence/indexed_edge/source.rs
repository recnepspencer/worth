//! Source expectation exercising the same installed indexed query and MVCC comparison.
use super::super::{queries::*, schema::*};
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_query::*, application_schema::*, *,
};
use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestMutationDenial,
    },
    primary_graph::*,
};

#[derive(Clone, Debug, WorthValue)]
pub struct ObserveStrength {
    pub project: u64,
    pub strength: u64,
}
#[derive(Clone, Debug)]
pub struct StrengthObserved;
#[derive(Clone, Debug)]
pub enum StrengthObservationDenied {}
worth_query_structured_value_binding!(pub ObserveStrengthInput for ObserveStrength { identity: "related-absence.observe-strength.input.v1" });
worth_query_structured_value_binding!(pub ObserveStrengthResult for StrengthObserved { identity: "related-absence.observe-strength.result.v1" });
worth_query_structured_value_binding!(pub ObserveStrengthDenial for StrengthObservationDenied { identity: "related-absence.observe-strength.denial.v1" });
worth_query_operation!(pub ObserveStrengthOp for Schema, input ObserveStrengthInput;
    access { read_fields: [select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey")]; });

pub struct ObserveStrengthBinding;
impl ApplicationMutationAdmissionBinding<Schema> for ObserveStrengthBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<Schema> for ObserveStrengthBinding {
    type Input = ObserveStrength;
    type InputBinding = ObserveStrengthInput;
    type Result = StrengthObserved;
    type ResultBinding = ObserveStrengthResult;
    type IdempotencyKey = String;
    type Operation = ObserveStrengthOp;
    type Decision = ();
    type Denial = StrengthObservationDenied;
    type DenialBinding = ObserveStrengthDenial;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<ProjectKey>;
    type PrincipalBinding = PrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<StrengthQuery>;
    const IDENTITY: &'static str = "related-absence.observe-strength.v1";
    const HANDLER_IDENTITY: &'static str = "related-absence.observe-strength-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "related-absence.observe-strength-key.v1";
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Schema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Program;
    fn scope_field() -> ProjectKey {
        select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        PrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        PrincipalBinding::reference()
    }
    fn expected_source_parameters(
        input: &ObserveStrength,
    ) -> Result<Option<ApplicationQueryParameterSet<StrengthQuery>>, ApplicationValueEncodeDenial>
    {
        ApplicationQueryParameterSet::new()
            .bind(strength_param(), input.strength)
            .map(Some)
    }
}
impl ApplicationMutationIntent<Schema> for ObserveStrength {
    type Binding = ObserveStrengthBinding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(
        &self,
    ) -> <ObserveStrengthBinding as ApplicationMutationBinding<Schema>>::ScopeBinding {
        ApplicationMutationFieldScope::new(
            select_field::<_, _, _, u64, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            self.project,
        )
    }
}
pub struct ObserveStrengthHandler;
impl OperationHandler<Schema, ObserveStrengthBinding> for ObserveStrengthHandler {
    fn decide(
        &self,
        _: &ObserveStrength,
        _: &mut DecisionReader<'_, '_, '_, Schema, ObserveStrengthBinding>,
    ) -> Result<(), HandlerFailure<StrengthObservationDenied>> {
        Ok(())
    }
    fn build_candidate(
        &self,
        _: &ObserveStrength,
        _: (),
        _: &mut CandidateWriter<'_, Schema, ObserveStrengthBinding>,
    ) -> Result<StrengthObserved, HandlerFailure<StrengthObservationDenied>> {
        Ok(StrengthObserved)
    }
}

#[test]
fn relation_field_equality_routes_negative_source_into_mvcc_conflict() {
    let host = install(&[task(1, 1, "open", 1), task(2, 1, "open", 2)], &[]);
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let admitted = host.runtime().request(&principal, &scope);
    let result = admitted
        .query(StrengthIntent {
            project: 1,
            strength: 7,
        })
        .execute()
        .unwrap();
    assert!(result.rows().is_empty());
    let source = result.result_set_observation().unwrap().source().clone();
    let observe = |key: &str| {
        host.runtime()
            .request(&principal, &scope)
            .advanced()
            .mutate(ObserveStrength {
                project: 1,
                strength: 7,
            })
            .expect_source(source.clone())
            .idempotency(&key.to_owned())
            .execute_in_program(
                &host,
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            )
    };
    assert!(matches!(
        observe("unmoved-key"),
        Ok(WorthQueryApplicationMutationOutcome::Committed { .. })
    ));
    run_mutate(
        &host,
        MutateBoard {
            project: 1,
            op: 2,
            task: 1,
            other: 2,
            text: String::new(),
        },
        1,
    );
    match observe("changed-key") {
        Err(WorthQueryApplicationRequestMutationDenial::Handler(
            MutationHandlerExecutionDenial::Attempt(cause),
        )) => assert_eq!(
            cause.kind(),
            WorthQueryApplicationAttemptDenialKind::SourceChanged
        ),
        other => panic!("expected the recorded empty bucket to conflict: {other:?}"),
    }
}
