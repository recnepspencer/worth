//! A sprint board: members staff sprints, sprints plan tasks and tasks cite
//! memos. A member reaches a task only through a sprint it staffs.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryAction,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub use notes::TaskNotes;

pub const BOARD: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("governed-inspect.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.governed-inspect.dx",
    name = "governed_inspect_dx",
    members(super::program::BoardContribution)
)]
pub struct BoardSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "governed_inspect_dx",
    bindings = Codecs,
    members(Member, Mapping, Sprint, Task, Memo, Budget)
)]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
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
    aspects(MemberFacts),
    relations(Staffs),
    reference(BoardSchema, Records)
)]
pub struct Member;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingMember),
    reference(BoardSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(SprintFacts),
    relations(WithAspects<Plans, (PlanFacts,)>),
    reference(BoardSchema, Records)
)]
pub struct Sprint;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(TaskFacts, TaskNotes),
    relations(Cites),
    reference(BoardSchema, Records)
)]
pub struct Task;

/// A memo has no unique key of its own.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(MemoFacts), reference(BoardSchema, Records))]
pub struct Memo;

/// Disclosed, but no reach covers it.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(BudgetFacts), reference(BoardSchema, Records))]
pub struct Budget;

#[derive(WorthQueryRelation)]
#[worth_query(to = Member, from = Mapping, reference(BoardSchema, Records))]
pub struct MappingMember;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Sprint, from = Member, reference(BoardSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Staffs;

/// A sprint plans a task for some story points.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Task, from = Sprint, reference(BoardSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Plans;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Memo, from = Task, reference(BoardSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Cites;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MemberFacts, fragment = Records, entity = Member, legacy_aliases)]
pub struct MemberRow {
    #[worth_query(equality, unique, read_only)]
    pub member_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping, legacy_aliases)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SprintFacts, fragment = Records, entity = Sprint, legacy_aliases)]
pub struct SprintRow {
    #[worth_query(equality, unique, read_only)]
    pub sprint_id: String,
}

/// `hours` is never disclosed to a contractor.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = TaskFacts, fragment = Records, entity = Task, legacy_aliases)]
pub struct TaskRow {
    #[worth_query(equality, unique, read_only)]
    pub task_id: String,
    pub label: String,
    pub hours: u64,
}

/// A second aspect of a task whose field shares the name `label`.
pub mod notes {
    use super::*;

    #[derive(WorthQueryRecord)]
    #[worth_query(bindings = Codecs, aspect = TaskNotes, fragment = Records, entity = Task, legacy_aliases)]
    pub struct TaskNotesRow {
        pub label: String,
    }
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MemoFacts, fragment = Records, entity = Memo, legacy_aliases)]
pub struct MemoRow {
    pub text: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = BudgetFacts, fragment = Records, entity = Budget, legacy_aliases)]
pub struct BudgetRow {
    #[worth_query(equality, unique, read_only)]
    pub budget_id: String,
    pub amount: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = PlanFacts)]
pub struct PlanRow {
    /// A seeded plan has none.
    pub points: Option<u64>,
}

pub type Points = RelationFieldSelection<Records, Sprint, Plans, PlanFacts, u64>;

pub fn plan_points() -> Points {
    select_relation_field(Records, Sprint, Plans, PlanFacts, "Points")
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(BOARD, denial)
});

worth_query_principal_binding! {
    pub MemberBinding in BoardSchema, mapping Mapping => Member {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingMember,
        principal: MemberId = MemberFacts::member_id(),
    }
    context pub Desk {
        idempotency: u64 = worth_query_identity!(BOARD, idempotency),
        denial: BodyDenial,
    }
}

/// The owner opens `task` in `sprint`, planned for `points`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BoardSchema, context = Desk, namespace = BOARD, member,
    input = OpenTaskInput, operation = OpenTaskOp, binding = OpenTaskBinding,
    scope = MemberId, scope_const = super::program::OWNER,
    delivery = TaskOpened, result = UnitApplicationValueBinding,
    decision = super::handler::OpenDecision, program, principal_only,
    access(
        read_entities: [Sprint];
        read_fields: [SprintFacts::sprint_id()];
        writes: [TaskFacts::task_id(), TaskFacts::label(), TaskFacts::hours(), TaskNotes::label()];
        creates: [Task];
        links: [Plans];
    )
)]
pub struct OpenTask {
    pub sprint: String,
    pub task: String,
    pub label: String,
    pub points: u64,
}

/// The owner relabels `task`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BoardSchema, context = Desk, namespace = BOARD, member,
    input = RelabelInput, operation = RelabelOp, binding = RelabelBinding,
    scope = MemberId, scope_const = super::program::OWNER,
    delivery = TaskRelabelled, result = UnitApplicationValueBinding,
    decision = super::handler::RelabelDecision, program, principal_only,
    access(
        read_entities: [Task];
        read_fields: [TaskFacts::task_id(), TaskFacts::label()];
        writes: [TaskFacts::label()];
    )
)]
pub struct Relabel {
    pub task: String,
    pub label: String,
}

impl OperationWrites<RelabelOp> for Label {}
impl OperationWrites<OpenTaskOp> for Points {}
