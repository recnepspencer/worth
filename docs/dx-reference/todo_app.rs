//! Open a task board with an authenticated owner and build a typed edit.
use worth_query_decl::facade::{
    application_program::ApplicationRuleLeaf, application_schema::fragment::*, authentication::*,
    worth_query_principal_binding, worth_query_principal_issuer, WorthQueryEdit, WorthQueryFeature,
    WorthQueryProgram, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::{
    facade::{
        application_installation::ApplicationBuildIdentity,
        primary_graph::WorthQueryApplicationPrincipalKey, WorthQueryHomeOpenDisposition,
    },
    Home, HomeConfig, InstallableProgram,
};

worth_query_decl::facade::worth_query_native_scalar_bindings!(pub BoardCodecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for BoardCodecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for BoardCodecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}
#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "reference.tasks", bindings = BoardCodecs, members(Task, Owner, Login, BoardPrincipal))]
pub struct Tasks;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(TaskFacts))]
pub struct Task;
#[derive(WorthQueryRecord)]
#[worth_query(bindings = BoardCodecs, aspect = TaskFacts, fragment = Tasks, entity = Task, columns_only)]
pub struct TaskRow {
    pub title: String,
    #[worth_query(optional_record)]
    pub schedule: Option<Schedule>,
}
#[derive(Clone, WorthQueryRecord)]
#[worth_query(bindings = BoardCodecs, aspect = ScheduleRecord)]
pub struct Schedule {
    pub day: u64,
    pub hour: Option<u64>,
}
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Tasks, entity = Task, aspect = TaskFacts)]
pub struct ReviseTask {
    #[worth_query(column = TaskRow::COL.title)]
    pub title: FieldEdit<String>,
    #[worth_query(optional_record = TaskRow::COL.schedule)]
    pub schedule: FieldEdit<Schedule>,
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
#[worth_query(to = Owner, from = Login, reference(Tasks, Tasks))]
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
worth_query_principal_binding! {
    pub BoardPrincipal in Tasks, mapping Login => Owner {
        identity: LoginRow::COL.external_id, status: LoginRow::COL.status,
        target: LoginOwner, principal: OwnerKey = OwnerRow::COL.owner_key,
    }
}

#[derive(WorthQueryFeature)]
#[worth_query(schema = Tasks, identity = "reference.tasks.board")]
pub struct Board;
#[derive(WorthQueryProgram)]
#[worth_query(schema = Tasks, identity = "reference.tasks.program", contributions = (), features = Board, rules = ApplicationRuleLeaf)]
pub struct TaskProgram;
impl InstallableProgram for TaskProgram {
    type Schema = Tasks;
}

pub fn main() {
    let build = ApplicationBuildIdentity::parse("1757de01-5b67-4ce5-bd09-ffa4262324fd").unwrap();
    let config = HomeConfig::desktop_default(build).with_initial_state(|_, graph, installed| {
        graph.bind_principal(
            &installed
                .principal_binding(BoardPrincipal::reference())
                .unwrap(),
            WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
            1,
            WorthQueryExternalPrincipalIdentity::new(LocalIssuer, "owner").unwrap(),
            WorthQueryPrincipalMappingStatus::Enabled,
        )
    });
    let home = Home::<TaskProgram>::open_memory(config).unwrap();
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Created
    );

    let edit = ReviseTask {
        title: FieldEdit::Set("Close books".into()),
        schedule: FieldEdit::Set(Schedule { day: 1, hour: None }),
    };
    let (mut fields, mut records) = edit.into_edit().unwrap().into_changes();
    assert_eq!(fields.next().unwrap().0.field(), TaskRow::COL.title.field());
    assert!(records.next().is_some());
}
