//! Program assembly refuses every cross-declaration contradiction, naming
//! the declaration at fault and the fix.

use worth_query_decl::{
    ActionDecl, ActionWrite, BoundedString, CanonicalF64, CompareOp, EntityDecl, EntityRef, Error,
    Evaluation, FieldDecl, GraphLaw, IndexDecl, IndexKind, MemoFootprint, OneOfDecl, OrderDecl,
    ParamDecl, ProducerDecl, ProgramDecl, ProgramParts, QueryDecl, RelationDecl, RowScope,
    SecretField, SortDirection, WorthEntity, WorthIndex, WorthManagedIndex, WorthProducer,
    WorthQuery, WorthRecord, WorthRelation, WorthRow, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "refuse.site", scope = home)]
pub struct Site {
    pub code: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "refuse.task")]
pub struct Task {
    #[worth(weak_ref = "site of origin")]
    pub site: EntityRef<Site>,
    pub score: CanonicalF64,
    pub rank: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "refuse.pin", scope = home)]
pub struct Pin {
    #[worth(weak_ref = "pinned task history")]
    pub task: EntityRef<Task>,
}

#[derive(WorthSchema)]
#[worth(entity = "refuse.lane")]
pub struct Lane {
    pub rank: u32,
}

#[derive(WorthRecord)]
#[worth(record = "refuse.active", aspect_of = Lane)]
pub struct Active {
    pub since: u32,
}

#[derive(WorthRecord)]
#[worth(record = "refuse.idle", aspect_of = Lane)]
pub struct Idle {
    pub since: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "refuse.badge")]
pub struct Badge {
    pub pin: SecretField<u32>,
    pub rank: u32,
}

#[derive(WorthRecord)]
#[worth(record = "refuse.loose", scope = branch, key(rank))]
pub struct Loose {
    pub rank: u32,
}

#[derive(WorthSchema)]
#[worth(relation = "refuse.watches", from = Task, to = Site)]
pub struct Watches;

#[derive(WorthManagedIndex)]
#[worth(index = "refuse.by_score", on = Task, ordered(score))]
pub struct ByScore;

#[derive(WorthQuery)]
#[worth(query = "refuse.counted", from = Task, public, filter = "rank + 1")]
pub struct Counted;

#[derive(WorthProducer)]
#[worth(producer = "refuse.left", evaluation = fresh, output = u32, reads(Task), required, coupled(Right))]
pub struct Left;

#[derive(WorthProducer)]
#[worth(producer = "refuse.right", evaluation = fresh, output = u32, reads(Task), required)]
pub struct Right;

const TASKS: &[EntityDecl] = &[Site::ENTITY, Task::ENTITY];

fn refusal(parts: &ProgramParts) -> Error {
    match ProgramDecl::assemble("refuse.program", 1, parts) {
        Ok(_) => panic!("the program should be refused"),
        Err(error) => error,
    }
}

fn refused_as(parts: &ProgramParts, item: &str, reason: &str) {
    match refusal(parts) {
        Error::InvalidDeclaration {
            item: found,
            reason: why,
        } => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other}"),
    }
}

#[test]
fn assembly_refuses_undeclared_and_duplicate_names() {
    const MISSING: ProgramParts = ProgramParts::new().entities(&[Task::ENTITY]);
    assert!(
        matches!(refusal(&MISSING), Error::Undeclared { by, missing, .. } if by == "refuse.task" && missing == "refuse.site")
    );
    const TWICE: ProgramParts = ProgramParts::new().entities(&[Site::ENTITY, Site::ENTITY]);
    assert!(matches!(refusal(&TWICE), Error::DuplicateName { name } if name == "refuse.site"));
    const UNNAMED: ProgramParts = ProgramParts::new();
    assert!(matches!(
        ProgramDecl::assemble("Refuse Program", 1, &UNNAMED),
        Err(Error::InvalidName { .. })
    ));
    assert!(
        ProgramDecl::assemble("refuse.program", 1, &ProgramParts::new().entities(TASKS)).is_ok()
    );
}

#[test]
fn assembly_refuses_references_that_cross_scopes_the_wrong_way() {
    const PIN: ProgramParts =
        ProgramParts::new().entities(&[Site::ENTITY, Task::ENTITY, Pin::ENTITY]);
    refused_as(&PIN, "refuse.pin", "points from Home rows into Branch rows");
    const EDGE: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .relations(&[Watches::RELATION]);
    refused_as(&EDGE, "refuse.watches", "cross_context");
    const CROSSING: RelationDecl =
        RelationDecl::new("refuse.crossing", 1, "refuse.site", "refuse.task")
            .laws(&[worth_query_decl::GraphLaw::CrossContext]);
    const BACKWARDS: ProgramParts = ProgramParts::new().entities(TASKS).relations(&[CROSSING]);
    refused_as(
        &BACKWARDS,
        "refuse.crossing",
        "from home rows into branch rows",
    );
}

#[test]
fn assembly_refuses_a_table_id_not_derived_from_the_entity_name() {
    // The derive computes the table from the persisted name; a hand-built
    // declaration naming another table would let typed handles of one
    // entity admit rows of another.
    const STRAY: EntityDecl =
        EntityDecl::new("refuse.lane", Task::ENTITY.table(), 1, RowScope::Branch)
            .fields(Lane::FIELDS);
    const STRAYS: ProgramParts = ProgramParts::new().entities(&[STRAY]);
    refused_as(&STRAYS, "refuse.lane", "derive from the persisted names");
}

#[test]
fn assembly_refuses_one_of_members_that_are_not_aspects() {
    // The derive refuses `one_of(state = [Active, Loose])` at compile time
    // (`Loose` is not a `WorthAspect<Of = Lane>`); assembly refuses the
    // same contradiction in a hand-built declaration.
    const LANE: EntityDecl =
        EntityDecl::new("refuse.lane", Lane::ENTITY.table(), 1, RowScope::Branch)
            .fields(Lane::FIELDS)
            .one_of(&[OneOfDecl::new("state", &["refuse.active", "refuse.loose"])]);
    const LANES: ProgramParts = ProgramParts::new()
        .entities(&[LANE])
        .records(&[Active::RECORD, Loose::RECORD]);
    refused_as(&LANES, "refuse.loose", "must be an aspect of `refuse.lane`");
}

#[test]
fn assembly_refuses_producers_whose_coupling_or_memo_disagree() {
    const ONE_SIDED: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .producers(&[Left::PRODUCER, Right::PRODUCER]);
    refused_as(
        &ONE_SIDED,
        "refuse.left",
        "must be required and coupled back",
    );
    const STRAY_MEMO: ProducerDecl = ProducerDecl::new::<u32>("refuse.stray", 1, Evaluation::Fresh)
        .reads(&["refuse.task"])
        .memo(MemoFootprint::new(&[Site::CODE.id()]));
    const MEMO: ProgramParts = ProgramParts::new().entities(TASKS).producers(&[STRAY_MEMO]);
    refused_as(&MEMO, "refuse.stray", "does not read");
}

#[test]
fn assembly_refuses_indexes_and_filters_that_cannot_be_evaluated() {
    const FLOAT_KEY: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .indexes(&[ByScore::INDEX]);
    refused_as(
        &FLOAT_KEY,
        "refuse.by_score",
        "field `score` cannot be an ordered key",
    );
    const PAST_END: IndexDecl = IndexDecl::new(
        "refuse.past_end",
        "refuse.task",
        IndexKind::Ordered { fields: &[9] },
    );
    const UNKNOWN: ProgramParts = ProgramParts::new().entities(TASKS).indexes(&[PAST_END]);
    refused_as(&UNKNOWN, "refuse.past_end", "does not declare");
    const NUMERIC: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .queries(&[Counted::QUERY]);
    assert!(matches!(refusal(&NUMERIC), Error::Filter { query, .. } if query == "refuse.counted"));
    const UNKNOWN_FIELD: QueryDecl = QueryDecl::new("refuse.unknown", "refuse.task")
        .public()
        .filter("missing > 1");
    const UNKNOWN_FILTER: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .queries(&[UNKNOWN_FIELD]);
    assert!(
        matches!(refusal(&UNKNOWN_FILTER), Error::Filter { query, .. } if query == "refuse.unknown")
    );
}

#[test]
fn assembly_refuses_actions_and_producers_without_their_row_sets() {
    const SILENT: worth_query_decl::ActionDecl =
        worth_query_decl::ActionDecl::new("refuse.silent", 1)
            .fields(&[FieldDecl::of::<u32>("rank")]);
    const ACTION: ProgramParts = ProgramParts::new().entities(TASKS).actions(&[SILENT]);
    refused_as(&ACTION, "refuse.silent", "declares the rows it writes");
    const BLIND: ProducerDecl =
        ProducerDecl::new::<u32>("refuse.blind", 1, Evaluation::HistoryDependent);
    const PRODUCER: ProgramParts = ProgramParts::new().entities(TASKS).producers(&[BLIND]);
    refused_as(&PRODUCER, "refuse.blind", "declares what it reads");
}

#[test]
fn assembly_refuses_query_bindings_to_another_entity_or_a_secret_order() {
    const FOREIGN_PARAM: QueryDecl = QueryDecl::new("refuse.foreign_param", "refuse.task")
        .public()
        .params(&[ParamDecl::new("code", Site::CODE, CompareOp::Eq)]);
    const PARAM: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .queries(&[FOREIGN_PARAM]);
    refused_as(
        &PARAM,
        "refuse.foreign_param",
        "names field 0 of `refuse.site`",
    );
    const FOREIGN_ORDER: QueryDecl = QueryDecl::new("refuse.foreign_order", "refuse.task")
        .public()
        .order(&[OrderDecl::new(Site::CODE, SortDirection::Ascending)]);
    const ORDER: ProgramParts = ProgramParts::new()
        .entities(TASKS)
        .queries(&[FOREIGN_ORDER]);
    refused_as(
        &ORDER,
        "refuse.foreign_order",
        "not a field of `refuse.task`",
    );
    const SECRET_ORDER: QueryDecl = QueryDecl::new("refuse.by_pin", "refuse.badge")
        .public()
        .order(&[OrderDecl::new(Badge::PIN, SortDirection::Descending)]);
    const SECRET: ProgramParts = ProgramParts::new()
        .entities(&[Badge::ENTITY])
        .queries(&[SECRET_ORDER]);
    refused_as(&SECRET, "refuse.by_pin", "orders by a secret field");
    const BY_RANK: QueryDecl = QueryDecl::new("refuse.by_rank", "refuse.badge")
        .public()
        .order(&[OrderDecl::new(Badge::RANK, SortDirection::Descending)]);
    assert!(ProgramDecl::assemble(
        "refuse.program",
        1,
        &ProgramParts::new()
            .entities(&[Badge::ENTITY])
            .queries(&[BY_RANK])
    )
    .is_ok());
}

#[test]
fn assembly_refuses_a_prefix_of_anything_but_text() {
    const RANK_PREFIX: QueryDecl = QueryDecl::new("refuse.rank_prefix", "refuse.badge")
        .public()
        .params(&[ParamDecl::new("rank", Badge::RANK, CompareOp::StartsWith)]);
    const CODE_PREFIX: QueryDecl = QueryDecl::new("refuse.code_prefix", "refuse.site")
        .public()
        .params(&[ParamDecl::new("code", Site::CODE, CompareOp::StartsWith)]);
    refused_as(
        &ProgramParts::new()
            .entities(&[Badge::ENTITY])
            .queries(&[RANK_PREFIX]),
        "refuse.rank_prefix",
        "takes a prefix of a field that is not text",
    );
    const SITES: ProgramParts = ProgramParts::new()
        .entities(&[Site::ENTITY])
        .queries(&[CODE_PREFIX]);
    assert!(ProgramDecl::assemble("refuse.program", 1, &SITES).is_ok());
}

#[test]
fn an_action_field_must_exist_in_the_assembled_row() {
    const SHORT: EntityDecl = Task::ENTITY.fields(&[FieldDecl::of::<u32>("only")]);
    const EDIT: ActionDecl =
        ActionDecl::new("refuse.edit", 1).writes(&[ActionWrite::Field(Task::RANK.id())]);
    const PARTS: ProgramParts = ProgramParts::new().entities(&[SHORT]).actions(&[EDIT]);
    refused_as(
        &PARTS,
        "refuse.edit",
        "writes undeclared field 2 of `refuse.task`",
    );
}

#[test]
fn assembly_refuses_action_references_and_one_of_group_names_it_cannot_resolve() {
    const DANGLING: ActionDecl = ActionDecl::new("refuse.dangling", 1)
        .fields(&[FieldDecl::of::<EntityRef<Pin>>("pin")])
        .writes(&[ActionWrite::Row("refuse.task")]);
    const ACTION: ProgramParts = ProgramParts::new().entities(TASKS).actions(&[DANGLING]);
    assert!(
        matches!(refusal(&ACTION), Error::Undeclared { by, missing, .. } if by == "refuse.dangling" && missing == "refuse.pin")
    );
    const STATES: &[OneOfDecl] = &[
        OneOfDecl::new("state", &["refuse.active", "refuse.idle"]),
        OneOfDecl::new("state", &["refuse.loose", "refuse.active"]),
    ];
    const TWICE: EntityDecl =
        EntityDecl::new("refuse.lane", Lane::ENTITY.table(), 1, RowScope::Branch)
            .fields(Lane::FIELDS)
            .one_of(STATES);
    const RECORDS: &[worth_query_decl::RecordDecl] = &[Active::RECORD, Idle::RECORD, Loose::RECORD];
    const DUPLICATE: ProgramParts = ProgramParts::new().entities(&[TWICE]).records(RECORDS);
    refused_as(
        &DUPLICATE,
        "refuse.lane",
        "the one_of group `state` is declared twice",
    );
    const UNNAMED: EntityDecl =
        EntityDecl::new("refuse.lane", Lane::ENTITY.table(), 1, RowScope::Branch)
            .fields(Lane::FIELDS)
            .one_of(&[OneOfDecl::new("", &["refuse.active", "refuse.idle"])]);
    const NAMELESS: ProgramParts = ProgramParts::new().entities(&[UNNAMED]).records(RECORDS);
    assert!(matches!(refusal(&NAMELESS), Error::InvalidName { name } if name.is_empty()));
}

#[test]
fn assembly_refuses_an_orbit_that_must_be_reached_twice() {
    const LOOP: RelationDecl = RelationDecl::new("refuse.loop", 1, "refuse.task", "refuse.task")
        .laws(&[GraphLaw::Orbit, GraphLaw::MinReachability(2)]);
    const LOOPS: ProgramParts = ProgramParts::new().entities(TASKS).relations(&[LOOP]);
    refused_as(&LOOPS, "refuse.loop", "min_reachability is at most 1");
    const ONCE: RelationDecl = RelationDecl::new("refuse.loop", 1, "refuse.task", "refuse.task")
        .laws(&[GraphLaw::Orbit, GraphLaw::MinReachability(1)]);
    assert!(ProgramDecl::assemble(
        "refuse.program",
        1,
        &ProgramParts::new().entities(TASKS).relations(&[ONCE])
    )
    .is_ok());
}

#[test]
fn declaration_refusals_stay_small_enough_to_return_by_value() {
    let size = std::mem::size_of::<worth_query_decl::Error>();
    assert!(
        size <= 64,
        "worth_query_decl::Error is {size} bytes; box large payloads"
    );
}
