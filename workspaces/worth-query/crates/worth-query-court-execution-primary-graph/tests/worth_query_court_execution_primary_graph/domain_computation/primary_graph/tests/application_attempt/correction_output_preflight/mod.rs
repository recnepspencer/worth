//! Owner logic only: public correction courts separately prove actual source material.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::*;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::product_operation::correction_source::material::finish_derivation;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::product_operation::correction_source::material::source_outputs::read_checked;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::product_operation::correction_source::material::source_outputs::preflight::validate_witness;
use worth_query_execution::facade::domain_computation::WorthQueryCorrectionOutputProjectionDenial as D;
use worth_query_execution::facade::domain_computation::WorthQueryCorrectionDerivationDenial;
use std::any::TypeId;
use std::cell::RefCell;
use worth_foundational::facade::AspectValue;
use worth_foundational::facade::ScalarAspectType;
use worth_query_declaration::facade::application_aftermath::*;
use worth_query_declaration::facade::application_operation::*;
use worth_query_declaration::facade::application_schema::*;

pub type S = IdentityExecutionSchema;
pub type Base = ProgramRequiredMutationBinding;
pub struct CreatedSource;
pub struct Outputs;
pub struct Created;
impl ApplicationMutationOutputContract<S> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[Created::DESCRIPTOR];
}
impl WorthQueryApplicationOutputRole for Created {
    type Schema = S;
    type Contract = Outputs;
    type Entity = Account;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "created-account";
}
// Only the output contract differs. This source is used to construct typed
// witnesses; it is not installed or presented as a performed source occurrence.
impl ApplicationMutationBinding<S> for CreatedSource {
    type Input = <Base as ApplicationMutationBinding<S>>::Input;
    type InputBinding = <Base as ApplicationMutationBinding<S>>::InputBinding;
    type Operation = <Base as ApplicationMutationBinding<S>>::Operation;
    type Result = <Base as ApplicationMutationBinding<S>>::Result;
    type ResultBinding = <Base as ApplicationMutationBinding<S>>::ResultBinding;
    type IdempotencyKey = <Base as ApplicationMutationBinding<S>>::IdempotencyKey;
    type Decision = <Base as ApplicationMutationBinding<S>>::Decision;
    type Denial = <Base as ApplicationMutationBinding<S>>::Denial;
    type DenialBinding = <Base as ApplicationMutationBinding<S>>::DenialBinding;
    type Output = Outputs;
    type ScopeBinding = <Base as ApplicationMutationBinding<S>>::ScopeBinding;
    type PrincipalBinding = <Base as ApplicationMutationBinding<S>>::PrincipalBinding;
    type Mapping = <Base as ApplicationMutationBinding<S>>::Mapping;
    type Principal = <Base as ApplicationMutationBinding<S>>::Principal;
    type PrincipalIdentity = <Base as ApplicationMutationBinding<S>>::PrincipalIdentity;
    type PrincipalIdentityBinding =
        <Base as ApplicationMutationBinding<S>>::PrincipalIdentityBinding;
    type SourceExpectation = <Base as ApplicationMutationBinding<S>>::SourceExpectation;
    const IDENTITY: &'static str = "correction-output.preflight-source.v1";
    const HANDLER_IDENTITY: &'static str = Base::HANDLER_IDENTITY;
    const IDEMPOTENCY_IDENTITY: &'static str = Base::IDEMPOTENCY_IDENTITY;
    const WORKFLOW_POSTURE:
        worth_query_declaration::facade::application_operation::WorkflowPosture<S> =
        Base::WORKFLOW_POSTURE;
    fn scope_field() -> AccountStatus {
        Base::scope_field()
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        S,
        Self::PrincipalBinding,
        Self::Mapping,
        Self::Principal,
        Self::PrincipalIdentity,
        Self::PrincipalIdentityBinding,
    > {
        Base::principal_binding()
    }
}

pub struct OtherNativeCodec;
impl ApplicationScalarValueBinding for OtherNativeCodec {
    type Value = String;
    type Unit = ();
    type Decode = ApplicationValueDecodeAvailable;
    type Identity = ApplicationValueIsNotIdentity;
    type SignedAggregate = ApplicationValueSignedAggregateUnavailable;
    const IDENTITY_NAME: &'static str = StringApplicationValueBinding::IDENTITY_NAME;
    const SCALAR_FAMILY: ScalarAspectType = ScalarAspectType::String;
    const NATIVE_INPUT_ADMISSION: Option<ApplicationNativeInputDecodeProfile> =
        StringApplicationValueBinding::NATIVE_INPUT_ADMISSION;
    fn validate(value: &String) -> Result<(), ApplicationValueValidationDenial> {
        StringApplicationValueBinding::validate(value)
    }
    fn encode(value: &String) -> Result<AspectValue, ApplicationValueEncodeDenial> {
        StringApplicationValueBinding::encode(value)
    }
}
impl ApplicationReadableScalarValueBinding for OtherNativeCodec {
    fn decode(value: &AspectValue) -> Result<String, ApplicationValueDecodeDenial> {
        StringApplicationValueBinding::decode(value)
    }
}
use worth_query_declaration::facade::application_schema::fragment::{self, *};
struct HostileRecords;
impl Fragment for HostileRecords {
    type Truth = worth_query_declaration::facade::application_schema::fragment::Branched;
    const NAME: &'static str = <ExecutionRecords as Fragment>::NAME;
    type Bindings = HostileBindings;
    type Members = (Account,);
}
struct HostileBindings;
impl BindingSet for HostileBindings {
    type Work<'a> = ValueDecodeAdmission<'a>;
    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        run(work)
    }
}
impl Scalar<String> for HostileBindings {
    type Binding = OtherNativeCodec;
}
impl Scalar<u64> for HostileBindings {
    type Binding = U64ApplicationValueBinding;
}
impl fragment::Record<AccountPolicyValue> for HostileBindings {
    fn record() -> impl Shape<AccountPolicyValue, Self> {
        fragment::field("AccountIdentity", |row: &AccountPolicyValue| {
            row.account_identity.clone()
        })
        .equality_queryable(true)
        .read_only()
        .and("AccountStatus", |row: &AccountPolicyValue| {
            row.account_status.clone()
        })
        .equality_queryable(true)
        .and("AccountLabel", |row: &AccountPolicyValue| {
            row.account_label.clone()
        })
        .equality_queryable(true)
        .and("AccountNote", |row: &AccountPolicyValue| {
            row.account_note.clone()
        })
        .equality_queryable(true)
        .and("AccountScore", |row: &AccountPolicyValue| row.account_score)
        .build(
            |account_identity,
             account_status,
             account_label,
             account_note,
             account_score,
             _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(AccountPolicyValue {
                    account_identity,
                    account_status,
                    account_label,
                    account_note,
                    account_score,
                })
            },
        )
    }
}
pub fn field() -> ApplicationCorrectionOutputField<S> {
    ApplicationCorrectionOutput::<CreatedSource, Created>::field(select_field::<
        _,
        _,
        _,
        String,
        _,
        _,
    >(
        ExecutionRecords,
        Account,
        AccountPolicy,
        "AccountStatus",
    ))
}
pub fn other_codec() -> ApplicationCorrectionOutputField<S> {
    ApplicationCorrectionOutput::<CreatedSource, Created>::field(FieldSelection::<
        HostileRecords,
        Account,
        AccountPolicy,
        String,
    >::at("AccountStatus"))
}

#[test]
fn correction_output_preflight_checks_source_manifest_and_native_codec() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let catalog = world.application.installed_schema().value_bindings();
    let field = field();
    let manifest = [field.declaration().unwrap().clone()];
    let source = TypeId::of::<CreatedSource>();
    validate_witness(source, &manifest, catalog, &field).unwrap();
    assert!(matches!(
        validate_witness(TypeId::of::<Base>(), &manifest, catalog, &field),
        Err(D::ForeignWitness)
    ));
    let undeclared = ApplicationCorrectionOutput::<CreatedSource, Created>::field(select_field::<
        _,
        _,
        _,
        String,
        _,
        _,
    >(
        ExecutionRecords,
        Account,
        AccountPolicy,
        "AccountLabel",
    ));
    assert!(matches!(
        validate_witness(source, &manifest, catalog, &undeclared),
        Err(D::UndeclaredField)
    ));
    let other = other_codec();
    assert_eq!(
        other.declaration().unwrap(),
        field.declaration().unwrap(),
        "portable field meaning is identical"
    );
    assert_ne!(
        other.binding_recipe().binding_type(),
        field.binding_recipe().binding_type()
    );
    assert!(matches!(
        validate_witness(source, &manifest, catalog, &other),
        Err(D::FieldMeaningMismatch)
    ));
}

#[test]
fn correction_output_preflight_refusal_survives_a_successful_callback() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let catalog = world.application.installed_schema().value_bindings();
    let field = field();
    let manifest = [field.declaration().unwrap().clone()];
    let failure = RefCell::new(None);
    let mut calls = 0;
    let mut callback = || {
        let ignored = read_checked(&failure, || {
            validate_witness(
                TypeId::of::<CreatedSource>(),
                &manifest,
                catalog,
                &other_codec(),
            )
        });
        assert!(matches!(
            ignored,
            Err(ApplicationCorrectionSourceFieldDenial::Refused)
        ));
        let refused_again = read_checked(&failure, || {
            calls += 1;
            Ok(())
        });
        assert!(refused_again.is_err());
        Ok::<_, ApplicationCorrectionDerivationDenial>("plausible corrective intent")
    };
    let result = callback();
    assert_eq!(calls, 0, "a failed reader performs no further field reads");
    assert!(matches!(
        finish_derivation(result, failure.into_inner()),
        Err(WorthQueryCorrectionDerivationDenial::SourceOutput(
            D::FieldMeaningMismatch
        ))
    ));
    assert_eq!(
        finish_derivation(Ok("lawful twin"), None).unwrap(),
        "lawful twin"
    );
}
