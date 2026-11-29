//! An ordinary installed operation publishes the cause; it never calls a consumer.
pub use super::super::{
    operation::{Denied, DeniedBinding, Written, WrittenBinding},
    schema::*,
};
pub use super::cause::{Changed, ChangedBinding, ValueChanged};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*},
    primary_graph::*,
    *,
};

worth_query_operation!(pub PublishValue for AdmissionSchema, input ChangedBinding);
worth_query_operation_emits!(PublishValue => [ValueChanged]);
pub struct PublishBinding;
pub type Scope = ApplicationMutationFieldScope<DocumentIdentityField>;
impl ApplicationMutationAdmissionBinding<AdmissionSchema> for PublishBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<AdmissionSchema> for PublishBinding {
    type Input = Changed;
    type InputBinding = ChangedBinding;
    type Result = Written;
    type ResultBinding = WrittenBinding;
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
    const IDENTITY: &'static str = "canonical-admission.publish-binding.v1";
    const HANDLER_IDENTITY: &'static str = "canonical-admission.publish-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "canonical-admission.publish-command.v1";
    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            StorageModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        AdmissionSchema,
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
impl ApplicationMutationIntent<AdmissionSchema> for Publish {
    type Binding = PublishBinding;
    fn input(&self) -> &Changed {
        &self.changed
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(
            select_field::<_, _, _, String, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.changed.identity.clone(),
        )
    }
}
pub struct Handler;
impl OperationHandler<AdmissionSchema, PublishBinding> for Handler {
    fn decide(
        &self,
        _: &Changed,
        _: &mut DecisionReader<'_, '_, '_, AdmissionSchema, PublishBinding>,
    ) -> Result<(), HandlerFailure<Denied>> {
        Ok(())
    }
    fn build_candidate(
        &self,
        input: &Changed,
        _: (),
        writer: &mut CandidateWriter<'_, AdmissionSchema, PublishBinding>,
    ) -> Result<Written, HandlerFailure<Denied>> {
        match writer.emit(ValueChanged::reference(), input.clone()) {
            Ok(()) => Ok(Written { counter: 0 }),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
