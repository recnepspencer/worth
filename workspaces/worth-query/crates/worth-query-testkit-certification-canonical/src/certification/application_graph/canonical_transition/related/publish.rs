//! An actual installed effect publication owns the live cause.
pub use super::cause::{Changed, ChangedBinding, ValueChanged};
pub use super::{
    producer::{Denied, DeniedBinding, Published, PublishedBinding},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*},
    primary_graph::*,
    *,
};

worth_query_operation!(pub PublishValue for CanonicalSchema, input ChangedBinding);
worth_query_operation_emits!(PublishValue => [ValueChanged]);
pub struct PublishBinding;
pub type Scope = ApplicationMutationFieldScope<DerivedIdentityField>;
impl ApplicationMutationAdmissionBinding<CanonicalSchema> for PublishBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<CanonicalSchema> for PublishBinding {
    type Input = Changed;
    type InputBinding = ChangedBinding;
    type Result = Published;
    type ResultBinding = PublishedBinding;
    type IdempotencyKey = u64;
    type Operation = PublishValue;
    type Decision = ();
    type Denial = Denied;
    type DenialBinding = DeniedBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "canonical-related.publish-binding.v1";
    const HANDLER_IDENTITY: &'static str = "canonical-related.publish-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "canonical-related.publish-command.v1";
    fn scope_field() -> DerivedIdentityField {
        select_field::<_, _, _, String, _, _>(
            StorageModel,
            Derived,
            DerivedFacts,
            "DerivedIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        CanonicalSchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}

#[derive(Clone)]
pub struct Publish {
    pub changed: Changed,
}
impl ApplicationMutationIntent<CanonicalSchema> for Publish {
    type Binding = PublishBinding;
    fn input(&self) -> &Changed {
        &self.changed
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(
            select_field::<_, _, _, String, _, _>(
                StorageModel,
                Derived,
                DerivedFacts,
                "DerivedIdentityField",
            ),
            self.changed.identity.clone(),
        )
    }
}
pub struct Handler;
impl OperationHandler<CanonicalSchema, PublishBinding> for Handler {
    fn decide(
        &self,
        _: &Changed,
        _: &mut DecisionReader<'_, '_, '_, CanonicalSchema, PublishBinding>,
    ) -> Result<(), HandlerFailure<Denied>> {
        Ok(())
    }
    fn build_candidate(
        &self,
        input: &Changed,
        _: (),
        writer: &mut CandidateWriter<'_, CanonicalSchema, PublishBinding>,
    ) -> Result<Published, HandlerFailure<Denied>> {
        match writer.emit(ValueChanged::reference(), input.clone()) {
            Ok(()) => Ok(Published),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
