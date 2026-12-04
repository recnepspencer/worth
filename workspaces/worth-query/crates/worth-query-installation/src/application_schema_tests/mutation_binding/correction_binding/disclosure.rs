use super::*;
use worth_query_declaration::facade::application_query::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;

worth_query_declaration::worth_query_application_query!(
    pub(super) HistoryQuery for MutationSchema, identity "fixture.history.v1",
    parameters TestInputBinding, result TestInputBinding,
    scope FixtureEntity => "FixtureEntity", name "correction-history"
);
pub(super) type HistoryBinding = Disclosure<FixturePrincipalIdentityField>;
type OtherScope = Disclosure<FixtureMappingStatusField>;

pub(super) struct Disclosure<Field>(std::marker::PhantomData<Field>);
pub(super) trait DisclosureField:
    worth_query_declaration::facade::application_schema::fragment::RecordSelection<
    Entity = FixtureEntity,
>
{
    fn select() -> Self;
}
impl DisclosureField for FixturePrincipalIdentityField {
    fn select() -> Self {
        select_field::<_, _, _, u64, _, _>(
            InstallationFields,
            FixtureEntity,
            FixtureIdentityAspect,
            "PrincipalIdentityField",
        )
    }
}
impl DisclosureField for FixtureMappingStatusField {
    fn select() -> Self {
        Self::at("MappingStatusField")
    }
}

impl<Field: DisclosureField + 'static> ApplicationQueryBinding<MutationSchema>
    for Disclosure<Field>
{
    type Input = TestInput;
    type InputBinding = TestInputBinding;
    type Query = HistoryQuery;
    type ParameterBinding = TestInputBinding;
    type ResultBinding = TestInputBinding;
    type ScopeBinding = ApplicationQueryFieldScope<Field>;
    type PrincipalBinding = PrincipalBinding;
    type Mapping = FixtureEntity;
    type Principal = FixtureEntity;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    const IDENTITY: &'static str = "fixture.history-binding.v1";
    const LIMITS: ApplicationQueryBindingLimits = ApplicationQueryBindingLimits::results(1);
    fn scope_field() -> Field {
        Field::select()
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        MutationSchema,
        PrincipalBinding,
        FixtureEntity,
        FixtureEntity,
        u64,
        U64ApplicationValueBinding,
    > {
        test_principal_binding::<MutationSchema>()
    }
}

#[test]
fn correction_disclosure_must_share_the_source_scope_field() {
    let source = MutationBinding::descriptor();
    let inventory = BTreeMap::from([(source.identity().to_owned(), &source)]);
    let mut association = parts(&source);
    association.disclosure = DeclaredCorrectionDisclosure::of::<MutationSchema, OtherScope>();
    let queries = [OtherScope::descriptor()];
    let denial = resolve_correction_binding(
        &members(&source, association),
        &source,
        &inventory,
        &queries,
    )
    .unwrap_err();
    assert_eq!(
        denial.aftermath_denial().unwrap().kind(),
        AftermathKind::CorrectionDisclosureScopeMismatch,
    );
}
