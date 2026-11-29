//! Rename a task and read the committed title through an authenticated Session.
use serde::{Deserialize, Serialize};
use std::time::Duration;
use worth_query_decl::facade::{application_schema::fragment::*, authentication::*, *};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
        },
        application_installation::ApplicationBuildIdentity,
        primary_graph::{
            WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
            WorthQueryApplicationPrincipalKey, WorthQueryOperationBodyDenial,
        },
        worth_query_application_program,
    },
    Home, HomeConfig, InstallableProgram, Session,
};

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "reference.tasks", members(TaskContribution))]
pub struct TaskSchema;
#[derive(WorthQuerySchema)]
#[worth_query(fragment, bindings = BoardCodecs, members(Task, Owner, Login))]
pub struct Tasks;
worth_query_native_scalar_bindings!(pub BoardCodecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for BoardCodecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for BoardCodecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(TaskFacts), reference(TaskSchema, Tasks))]
pub struct Task;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = BoardCodecs, aspect = TaskFacts, fragment = Tasks, entity = Task, columns_only)]
pub struct TaskRow {
    #[worth_query(equality, unique, read_only)]
    pub key: u64,
    pub title: String,
}
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(OwnerFacts))]
pub struct Owner;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = BoardCodecs, aspect = OwnerFacts, fragment = Tasks, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
    pub owner_key: u64,
}
#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(LoginFacts), relations(LoginOwner))]
pub struct Login;
#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Login, reference(TaskSchema, Tasks))]
pub struct LoginOwner;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = BoardCodecs, aspect = LoginFacts, fragment = Tasks, entity = Login, columns_only)]
pub struct LoginRow {
    #[worth_query(equality)]
    pub external_id: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}
worth_query_principal_issuer!(LocalIssuer);
worth_query_authentication_audience!(BoardAudience);
worth_query_authentication_method!(LocalMethod);
const BOARD: application_identity::ApplicationIdentityNamespace =
    worth_query_identity_namespace!("reference.tasks");
worth_query_structured_value_binding!(pub BoardDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(BOARD, denial)
});
worth_query_principal_binding! {
    pub BoardPrincipal in TaskSchema, mapping Login => Owner {
        identity: LoginRow::COL.external_id,
        status: LoginRow::COL.status,
        target: LoginOwner,
        principal: OwnerKey = OwnerRow::COL.owner_key,
    }
    context pub BoardContext {
        idempotency: u64 = worth_query_identity!(BOARD, idempotency),
        denial: BoardDenial,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(schema = TaskSchema, context = BoardContext, namespace = BOARD, member,
    input = RenameInput, operation = RenameOp, binding = RenameBinding, delivery = Renamed,
    body, program, principal_only, reads(Task))]
pub struct Rename {
    #[worth_query(scope = TaskRow::COL.key)]
    pub key: u64,
    pub title: String,
}
#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = TaskSchema, root = Task, namespace = BOARD, member)]
pub struct TaskTitle {
    #[worth_query(field = TaskRow::COL.title)]
    pub title: String,
}
#[derive(Clone, Debug, WorthQuery)]
#[worth_query(schema = TaskSchema, context = BoardContext, namespace = BOARD, member,
    result = TaskTitle, root = Task, scope = TaskRow::COL.key, cardinality = ExactlyOne, limits = 1)]
pub struct ReadTask {
    #[worth_query(scope)]
    pub key: u64,
}

worth_query_application_program! {
    pub program TaskProgram for TaskSchema {
        identity: "reference.tasks.program",
        contribution: TaskContribution {
            identity: "reference.tasks.contribution",
            members: [Tasks, BoardPrincipal],
        },
        feature: Board => BoardDefinition / BoardRuntime {
            identity: "reference.tasks.board",
            query(ReadTaskBinding) {
                definition: ReadTaskQuery::definition();
            };
            body_action(RenameBinding, Renamed) {
                operation: RenameOp::reference()
                    .typed_body()
                    .assign_input(TaskRow::COL.title, Rename::title_input())
                    .finish_pure_definition()
                    .unwrap();
            };
        }
    }
}
impl InstallableProgram for TaskProgram {
    type Schema = TaskSchema;
}

pub fn main() {
    let clock = WorthQueryAdmissionClock::system();
    let owner = WorthQueryExternalPrincipalIdentity::new(LocalIssuer, "owner").unwrap();
    let build = ApplicationBuildIdentity::parse("1757de01-5b67-4ce5-bd09-ffa4262324fd").unwrap();
    let config = HomeConfig::desktop_default(build)
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| {
            graph.bind_principal(
                &installed
                    .principal_binding(BoardPrincipal::reference())
                    .unwrap(),
                WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
                1,
                owner.clone(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            graph.bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Task::reference(),
                    WorthQueryApplicationEntityKey::new("task-1").unwrap(),
                )
                .field(TaskRow::COL.key, 1)
                .field(TaskRow::COL.title, "Draft".to_owned()),
            )
        });
    let home = Home::<TaskProgram>::open_memory(config).unwrap();
    let principal = WorthQueryLocalProcessPrincipal::new(
        owner,
        BoardAudience,
        LocalMethod,
        Duration::from_secs(60),
    )
    .unwrap();
    let session: Session<'_, TaskProgram> = home.local_session(principal, &clock).unwrap();
    let before = session.query(ReadTask { key: 1 }).unwrap();
    assert_eq!(before[0].title, "Draft");
    let _commit = session
        .run(Rename {
            key: 1,
            title: "Close books".into(),
        })
        .unwrap();
    let after = session.query(ReadTask { key: 1 }).unwrap();
    assert_eq!(after[0].title, "Close books");
}
