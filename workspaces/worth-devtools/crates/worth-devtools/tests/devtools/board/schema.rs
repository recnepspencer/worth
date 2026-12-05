//! A sprint board: members staff sprints, sprints plan tasks, tasks cite
//! keyless memos and block one another. Hours add up across branches, cited
//! memos union, and a task never transitively blocks itself.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthManagedIndex,
    WorthQuery, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub use super::actions::*;

pub const BOARD: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth-devtools.board.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.devtools.board",
    name = "devtools_board",
    members(super::program::BoardContribution)
)]
pub struct BoardSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "devtools_board",
    bindings = Codecs,
    members(Member, Mapping, Sprint, Task, Memo)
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
    relations(Plans),
    reference(BoardSchema, Records)
)]
pub struct Sprint;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(TaskFacts),
    relations(Cites, Blocks),
    reference(BoardSchema, Records)
)]
pub struct Task;

/// A memo has no unique key of its own.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(MemoFacts), reference(BoardSchema, Records))]
pub struct Memo;

#[derive(WorthQueryRelation)]
#[worth_query(to = Member, from = Mapping, reference(BoardSchema, Records))]
pub struct MappingMember;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Sprint, from = Member, reference(BoardSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Staffs;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Task, from = Sprint, reference(BoardSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Plans;

/// Merges as an AdditiveSet: both branches' citations survive.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Memo, from = Task, reference(BoardSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Cites;

/// From a task to one it waits on; never a cycle. Its closure is
/// maintained up to four hops.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Task,
    from = Task,
    reference(BoardSchema, Records),
    acyclic,
    self_edges = false,
    unique = ApplicationRelationUniquenessScope::DirectedSemanticEdge,
    recursive(index = "blocks_closure", max_depth = 4, max_pairs = 4_096),
)]
pub struct Blocks;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MemberFacts, fragment = Records, entity = Member)]
pub struct MemberRow {
    #[worth_query(equality, unique, read_only)]
    pub member_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SprintFacts, fragment = Records, entity = Sprint)]
pub struct SprintRow {
    #[worth_query(equality, unique, read_only)]
    pub sprint_id: String,
}

/// `hours` is a MonotonicCounter, never disclosed to a contractor.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = TaskFacts, fragment = Records, entity = Task)]
pub struct TaskRow {
    #[worth_query(equality, unique, read_only)]
    pub task_id: String,
    pub label: String,
    pub hours: i64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MemoFacts, fragment = Records, entity = Memo)]
pub struct MemoRow {
    pub text: String,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(BOARD, denial)
});

worth_query_principal_binding! {
    pub MemberBinding in BoardSchema, mapping Mapping => Member {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingMember,
        principal: MemberRow::COL.member_id,
    }
    context pub Desk {
        idempotency: u64 = worth_query_identity!(BOARD, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = BoardSchema, root = Task, namespace = BOARD, member)]
pub struct TaskView {
    #[worth_query(field = TaskRow::COL.task_id)]
    pub id: String,
    #[worth_query(field = TaskRow::COL.label)]
    pub label: String,
}

/// A sprint's planned tasks: the source of the title index.
#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desk, namespace = BOARD, member,
    result = TaskView, public = true, root = Task, scope = SprintRow::COL.sprint_id, root_path(Plans),
    order_by(TaskView::id(), Ascending), live = whole_result, limits = 64,
)]
pub struct ReadSprint {
    #[worth_query(scope)]
    pub sprint: String,
}

/// Title-prefix index over task labels.
#[derive(WorthManagedIndex)]
#[worth_index(
    schema = BoardSchema, record = Task, source = ReadSprintBinding, probe = String,
    kind = text_prefix(TaskView::label()), namespace = "worth-devtools.board.title_prefix", version = 1,
)]
pub struct TitleIndex;
