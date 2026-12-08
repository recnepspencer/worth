use super::AttachmentPreferences;
use serde::Serialize;
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    application_schema::*, authentication::*, *,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationEntityKey,
    WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
};

use super::VaultSchema;

pub const VAULT: ApplicationIdentityNamespace = worth_query_identity_namespace!("example.vault");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Account, Mapping))]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
worth_query_binary_bindings!(Codecs; AttachmentPreferences);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(AccountFacts),
    relations(Owns),
    reference(VaultSchema, Records)
)]
pub struct Account;

#[derive(WorthQueryRelation)]
#[worth_query(from = Account, to = Account, reference(VaultSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit)]
pub struct Owns;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MapsTo),
    reference(VaultSchema, Records)
)]
pub struct Mapping;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Account, reference(VaultSchema, Records))]
pub struct MapsTo;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = AccountFacts, fragment = Records, entity = Account)]
pub struct AccountRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    #[worth_query(equality)]
    pub secret_revoked: Option<bool>,
    #[worth_query(secret, kms_scope = "vault.token", read_secret_ability = ReadSecret)]
    pub token: Option<SecretField<String>>,
    pub attachment: Option<BlobField>,
    pub preferences: Option<AttachmentPreferences>,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(VAULT, denial)
});

worth_query_principal_binding! {
    pub AccountBinding in VaultSchema, mapping Mapping => Account {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MapsTo,
        principal: AccountRow::COL.id,
    }
    context pub VaultContext {
        idempotency: u64 = worth_query_identity!(VAULT, idempotency),
        denial: BodyDenial,
    }
}

worth_query_ability!(pub Read scoped_to Account, in VaultSchema);
worth_query_ability!(pub ReadSecret scoped_to Account, in VaultSchema);
worth_query_policy!(pub ReadPolicy in VaultSchema);
worth_query_policy!(pub SecretPolicy in VaultSchema);

pub struct ReadAccess;
impl Registration<VaultSchema> for ReadAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<VaultSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<VaultSchema>, ApplicationSchemaDeclarationDenial>
    {
        let account = Account::reference();
        let own = || ApplicationAuthorizationPathBuilder::from_principal(account);
        let reader = || {
            own()
                .where_equal(
                    AccountRow::COL.id,
                    ApplicationEncodedScalarValue::try_new(1).unwrap(),
                )
                .unwrap()
                .where_equal(
                    AccountRow::COL.secret_revoked,
                    ApplicationEncodedScalarValue::try_new(false).unwrap(),
                )
                .unwrap()
        };
        Ok(builder
            .ability(Read::reference())
            .ability(ReadSecret::reference())
            .policy(ReadPolicy::reference())
            .policy(SecretPolicy::reference())
            .ability_policy(
                Read::reference(),
                ReadPolicy::reference(),
                [
                    own().allow(account),
                    own().forward(Owns::reference()).allow(account),
                ],
            )
            .ability_policy(
                ReadSecret::reference(),
                SecretPolicy::reference(),
                [
                    reader().allow(account),
                    reader().forward(Owns::reference()).allow(account),
                ],
            ))
    }
}

#[derive(Clone, Debug, Serialize, WorthQueryAction)]
#[worth_query(schema = VaultSchema, context = VaultContext, namespace = VAULT, member, program,
    decision = TokenTarget,
    access(creates: [Account]; init_records: [AccountRow];
        read_fields: [AccountRow::COL.id, AccountRow::COL.secret_revoked, AccountRow::COL.token];
        write_records: [AccountRow]; links: [Owns];))]
pub struct SetToken {
    #[worth_query(scope = AccountRow::COL.id)]
    pub actor: u64,
    pub id: u64,
    pub token: SecretInput<String>,
    pub revoke_secret: bool,
}

type Target = WorthQueryInvariantMutationTarget<VaultSchema, Account>;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

pub enum TokenTarget {
    Existing(Target),
    Fresh(Target),
}

#[derive(Default)]
pub struct SetTokenHandler;

impl OperationHandler<VaultSchema, SetTokenBinding> for SetTokenHandler {
    fn decide(
        &self,
        input: &SetToken,
        reader: &mut DecisionReader<'_, '_, '_, VaultSchema, SetTokenBinding>,
    ) -> Result<TokenTarget, Failure> {
        if let Some(target) = reader.resolve_optional_entity(AccountRow::COL.id, input.id)? {
            return Ok(TokenTarget::Existing(reader.write_target(&target)?));
        }
        let owner = reader.resolve_entity(AccountRow::COL.id, input.actor)?;
        Ok(TokenTarget::Fresh(reader.mutation_target(&owner)?))
    }

    fn build_candidate(
        &self,
        input: &SetToken,
        target: TokenTarget,
        writer: &mut CandidateWriter<'_, VaultSchema, SetTokenBinding>,
    ) -> Result<(), Failure> {
        let write = || -> Result<(), WorthQueryApplicationAttemptDenial> {
            let owner = match target {
                TokenTarget::Existing(target) => {
                    let entity = writer.projected_entity(&target)?;
                    writer.write_optional_field(
                        &entity,
                        AccountRow::WRITABLE_COLS.secret_revoked,
                        Some(input.revoke_secret),
                    )?;
                    return writer.write_secret_field(
                        &entity,
                        AccountRow::WRITABLE_COLS.token,
                        &input.token,
                    );
                }
                TokenTarget::Fresh(owner) => writer.projected_entity(&owner)?,
            };
            let key = WorthQueryApplicationEntityKey::new(input.id.to_string()).unwrap();
            let entity = writer.create_entity(Account::reference(), key)?;
            writer.initialize_field(&entity, AccountRow::COL.id, input.id)?;
            writer.initialize_secret_field(&entity, AccountRow::COL.token, &input.token)?;
            writer.link(
                Owns::reference(),
                format!("owns-{}", input.id),
                &owner,
                &entity,
            )
        };
        write().map_err(|cause| HandlerExecutionDenial::new(cause).into())
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = VaultSchema, root = Account, namespace = VAULT, member)]
pub struct TokenSummary {
    #[worth_query(field = AccountRow::COL.token)]
    pub token: Option<SecretField<String>>,
    #[worth_query(field = AccountRow::COL.preferences)]
    pub preferences: Option<AttachmentPreferences>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = VaultSchema, context = VaultContext, namespace = VAULT, member,
    result = TokenSummary, ability = Read::reference(), root = Account, scope = AccountRow::COL.id,
    cardinality = ExactlyOne, limits = 1)]
pub struct ReadToken {
    #[worth_query(scope)]
    pub id: u64,
}

#[derive(Clone, Debug, Serialize, WorthQueryAction)]
#[worth_query(
    schema = VaultSchema, context = VaultContext, namespace = VAULT, member, program,
    decision = Target,
    access(
        read_entities: [Account];
        reads_records: [AccountFacts];
        writes: [AccountRow::COL.attachment, AccountRow::COL.preferences];
    )
)]
pub struct SetAttachment {
    #[worth_query(scope = AccountRow::COL.id)]
    pub id: u64,
    pub byte: u8,
    pub replace: Option<u8>,
    pub refuse: bool,
    pub write_preferences: bool,
    pub exit_after_staging: bool,
}

#[derive(Default)]
pub struct SetAttachmentHandler;

impl OperationHandler<VaultSchema, SetAttachmentBinding> for SetAttachmentHandler {
    fn decide(
        &self,
        input: &SetAttachment,
        reader: &mut DecisionReader<'_, '_, '_, VaultSchema, SetAttachmentBinding>,
    ) -> Result<Target, Failure> {
        let entity = reader.resolve_entity(AccountRow::COL.id, input.id)?;
        Ok(reader.write_target(&entity)?)
    }

    fn build_candidate(
        &self,
        input: &SetAttachment,
        decision: Target,
        writer: &mut CandidateWriter<'_, VaultSchema, SetAttachmentBinding>,
    ) -> Result<(), Failure> {
        let target = writer.projected_entity(&decision)?;
        let bytes = vec![input.byte; 2 * 1024 * 1024];
        writer.stage_and_write_blob(&target, AccountRow::COL.attachment, &bytes)?;
        if let Some(byte) = input.replace {
            let mut view = writer.fragment(Records).map_err(HandlerExecutionDenial::new)?;
            let target = target.for_fragment();
            view.stage_and_write_blob(&target, AccountRow::COL.attachment, &vec![byte; bytes.len()]).map_err(HandlerExecutionDenial::new)?;
        }
        if input.write_preferences {
            writer.write_optional_field(
                &target, AccountRow::COL.preferences,
                Some(AttachmentPreferences::Retain { labels: vec!["report".into()], urgent: true }),
            )?;
        }
        if input.exit_after_staging {
            std::process::exit(77);
        }
        if input.refuse {
            return Err(HandlerFailure::domain_refusal("attachment_refused", "The attachment was refused."));
        }
        Ok(())
    }
}
