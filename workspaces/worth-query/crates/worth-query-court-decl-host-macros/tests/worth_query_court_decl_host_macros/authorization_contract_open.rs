//! A program whose action declares no authorization contract does not open,
//! and the real open refusal names that action at the top level.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::fragment::*, authentication::*, *};
use worth_query_host::{
    facade::{
        application_installation::ApplicationBuildIdentity,
        primary_graph::{
            WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
            WorthQueryApplicationPrincipalKey, WorthQueryOperationBodyDenial,
        },
        worth_query_application_program, WorthQueryUserFacingRefusal as _,
    },
    Home, HomeConfig, InstallableProgram,
};

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "court.unauthorized", members(LedgerContribution))]
pub struct LedgerSchema;
#[derive(WorthQuerySchema)]
#[worth_query(fragment, bindings = LedgerCodecs, members(Entry, Keeper, Login))]
pub struct Ledger;
worth_query_native_scalar_bindings!(pub LedgerCodecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for LedgerCodecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for LedgerCodecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(EntryFacts), reference(LedgerSchema, Ledger))]
pub struct Entry;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = LedgerCodecs, aspect = EntryFacts, fragment = Ledger, entity = Entry)]
pub struct EntryRow {
    #[worth_query(equality, unique, read_only)]
    pub key: u64,
    pub memo: String,
}
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(KeeperFacts))]
pub struct Keeper;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = LedgerCodecs, aspect = KeeperFacts, fragment = Ledger, entity = Keeper)]
pub struct KeeperRow {
    #[worth_query(equality, read_only)]
    pub keeper_key: u64,
}
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(LoginFacts), relations(LoginKeeper))]
pub struct Login;
#[derive(WorthQueryRelation)]
#[worth_query(to = Keeper, from = Login, reference(LedgerSchema, Ledger))]
pub struct LoginKeeper;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = LedgerCodecs, aspect = LoginFacts, fragment = Ledger, entity = Login)]
pub struct LoginRow {
    #[worth_query(equality)]
    pub external_id: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}
worth_query_principal_issuer!(LedgerIssuer);
const LEDGER: application_identity::ApplicationIdentityNamespace =
    worth_query_identity_namespace!("court.unauthorized");
worth_query_structured_value_binding!(pub LedgerDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(LEDGER, denial)
});
worth_query_principal_binding! {
    pub LedgerPrincipal in LedgerSchema, mapping Login => Keeper {
        identity: LoginRow::COL.external_id,
        status: LoginRow::COL.status,
        target: LoginKeeper,
        principal: KeeperRow::COL.keeper_key,
    }
    context pub LedgerContext {
        idempotency: u64 = worth_query_identity!(LEDGER, idempotency),
        denial: LedgerDenial,
    }
}

/// Registered by the program, but declares no abilities, capability or
/// `principal_only`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(schema = LedgerSchema, context = LedgerContext, namespace = LEDGER, member,
    input = AmendInput, operation = AmendOp, binding = AmendBinding, delivery = Amended,
    body, program, reads(Entry))]
pub struct Amend {
    #[worth_query(scope = EntryRow::COL.key)]
    pub key: u64,
    pub memo: String,
}

worth_query_application_program! {
    pub program LedgerProgram for LedgerSchema {
        identity: "court.unauthorized.program",
        contribution: LedgerContribution {
            identity: "court.unauthorized.contribution",
            members: [Ledger, LedgerPrincipal],
        },
        feature: Book => BookDefinition / BookRuntime {
            identity: "court.unauthorized.book",
            body_action(AmendBinding, Amended) {
                operation: AmendOp::reference()
                    .typed_body()
                    .assign_input(EntryRow::COL.memo, Amend::memo_input())
                    .finish_pure_definition()
                    .unwrap();
            };
        }
    }
}
impl InstallableProgram for LedgerProgram {
    type Schema = LedgerSchema;
}

#[test]
fn a_real_open_names_the_action_without_an_authorization_contract() {
    let keeper = WorthQueryExternalPrincipalIdentity::new(LedgerIssuer, "keeper").unwrap();
    let build = ApplicationBuildIdentity::parse("5c0a7f11-2b3e-4d6a-9e1f-7a8b9c0d1e2f").unwrap();
    let config = HomeConfig::desktop_default(build).with_initial_state(|_, graph, installed| {
        graph.bind_principal(
            &installed
                .principal_binding(LedgerPrincipal::reference())
                .unwrap(),
            WorthQueryApplicationPrincipalKey::new("keeper").unwrap(),
            1,
            keeper.clone(),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Entry::reference(),
                WorthQueryApplicationEntityKey::new("entry-1").unwrap(),
            )
            .field(EntryRow::COL.key, 1)
            .field(EntryRow::COL.memo, "Opening".to_owned()),
        )
    });
    let Err(denial) = Home::<LedgerProgram>::open_memory(config) else {
        panic!("a program action without an authorization contract does not open");
    };
    let operation = AmendOp::reference().name();
    assert_eq!(denial.missing_authorization_contract(), Some(operation));
    assert!(
        format!("{denial:?}").contains(&format!("MissingAuthorizationContract({operation})")),
        "the Debug refusal names {operation}: {denial:?}"
    );
    let summary = denial.user_summary();
    assert!(
        summary.user_message().contains(&format!("`{operation}`"))
            && summary.user_message().contains("declares no authorization"),
        "the user summary names {operation}: {}",
        summary.user_message()
    );
}
