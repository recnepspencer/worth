//! An ordinary registration: each commit creates one account in the existing
//! partition of the seeded `account-001` row (the bootstrap's main partition).
use super::*;
use worth_query_decl::facade::worth_query_operation_creates;
use worth_query_host::facade::primary_graph::WorthQueryApplicationEntityKey;

worth_query_operation!(pub OpenAccount for HomeIdentitySchema, input BalanceValueBinding);
worth_query_operation_reads!(OpenAccount => [FieldSelection<HomeRecords, Account, AccountIdentity, String>]);
worth_query_operation_creates!(OpenAccount => [Account]);
impl OperationRequiresAbility<OpenAccount> for OpenAccount {}

impl worth_query_decl::facade::application_schema::fragment::Registration<HomeIdentitySchema>
    for OpenAccount
{
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<HomeIdentitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<HomeIdentitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let principal =
            worth_query_decl::facade::application_schema::fragment::entity(HomeRecords, Principal);
        let account =
            worth_query_decl::facade::application_schema::fragment::entity(HomeRecords, Account);
        let ability =
            ApplicationAbilityRef::<HomeIdentitySchema, OpenAccount, Account>::from_schema_identifiers(
                "OpenFixtureAccount",
                account.name(),
            );
        let policy =
            ApplicationPolicyRef::<HomeIdentitySchema, OpenAccount>::from_schema_identifier(
                "FixtureAccountOpener",
            );
        Ok(builder
            .ability(ability)
            .policy(policy)
            .ability_policy(
                ability,
                policy,
                [
                    ApplicationAuthorizationPathBuilder::from_principal(principal)
                        .forward(super::super::schema::AccountOwner::reference())
                        .allow(account),
                ],
            )
            .operation(
                OpenAccount::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(OpenAccount::reference(), 4)
            .operation_requires_ability(OpenAccount::reference(), ability)
            .operation_read_field(
                OpenAccount::reference(),
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
            )
            .operation_create(OpenAccount::reference(), account)
            .operation_write(
                OpenAccount::reference(),
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
            )
            .operation_write(
                OpenAccount::reference(),
                FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
            ))
    }
}
impl worth_query_decl::facade::application_schema::fragment::Registration<HomeIdentitySchema>
    for OpenAccountBinding
{
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<HomeIdentitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<HomeIdentitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.application_mutation_binding::<Self>())
    }
}

pub struct OpenAccountBinding;
impl ApplicationMutationAdmissionBinding<HomeIdentitySchema> for OpenAccountBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<HomeIdentitySchema> for OpenAccountBinding {
    type Input = u64;
    type InputBinding = BalanceValueBinding;
    type Result = u64;
    type ResultBinding = BalanceValueBinding;
    type IdempotencyKey = u64;
    type Operation = OpenAccount;
    type Decision = WorthQueryInvariantMutationTarget<HomeIdentitySchema, Account>;
    type Denial = ();
    type DenialBinding = BalanceDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = BalanceScope;
    type PrincipalBinding = IdentityBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "worth.query.host.home.open-account.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.host.home.open-account-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.host.home.open-account-command.v1";
    fn scope_field() -> FieldSelection<HomeRecords, Account, AccountIdentity, String> {
        FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at("AccountNumber")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        HomeIdentitySchema,
        IdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        IdentityBinding::reference()
    }
}

/// Opens account `account-{id:03}` with balance `7 * id` beside `account-001`.
#[derive(Clone, Debug)]
pub struct OpenAccountNumber(pub u64);
impl ApplicationMutationIntent<HomeIdentitySchema> for OpenAccountNumber {
    type Binding = OpenAccountBinding;
    fn input(&self) -> &u64 {
        &self.0
    }
    fn scope_binding(&self) -> BalanceScope {
        BalanceScope::new(
            FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at("AccountNumber"),
            "account-001".to_owned(),
        )
    }
}

pub struct OpenAccountHandler;
impl OperationHandler<HomeIdentitySchema, OpenAccountBinding> for OpenAccountHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        _: &u64,
        reader: &mut DecisionReader<'_, '_, '_, HomeIdentitySchema, OpenAccountBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<HomeIdentitySchema, Account>, HandlerFailure<()>>
    {
        let context = reader
            .resolve_entity(
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
                "account-001".to_owned(),
            )
            .map_err(HandlerFailure::Execution)?;
        reader
            .mutation_target(&context)
            .map_err(HandlerFailure::Execution)
    }
    fn build_candidate(
        &self,
        id: &u64,
        context: WorthQueryInvariantMutationTarget<HomeIdentitySchema, Account>,
        writer: &mut CandidateWriter<'_, HomeIdentitySchema, OpenAccountBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let denied = |cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause));
        let context = writer.projected_entity(&context).map_err(denied)?;
        let key = WorthQueryApplicationEntityKey::new(format!("opened-account-{id}"))
            .expect("a nonempty account key");
        let account =
            worth_query_decl::facade::application_schema::fragment::entity(HomeRecords, Account);
        let created = writer
            .create_entity_in_context(&context, account, key)
            .map_err(denied)?;
        writer
            .initialize_field(
                &created,
                FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at(
                    "AccountNumber",
                ),
                format!("account-{id:03}"),
            )
            .map_err(denied)?;
        writer
            .initialize_field(
                &created,
                FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
                7 * *id,
            )
            .map_err(denied)?;
        Ok(*id)
    }
}
