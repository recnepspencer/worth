//! Program assembly refuses every cross-declaration contradiction, naming
//! the declaration at fault and the fix.

use worth_query_decl::{
    BoundedString, CanonicalF64, EntityDecl, EntityRef, Error, Evaluation, FieldDecl, IndexDecl,
    IndexKind, MemoFootprint, OneOfDecl, ProducerDecl, ProgramDecl, ProgramParts, QueryDecl,
    RelationDecl, RowScope, WorthEntity, WorthIndex, WorthManagedIndex, WorthProducer, WorthQuery,
    WorthRecord, WorthRelation, WorthRow, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "refuse.site", scope = home)]
pub struct Site {
    pub code: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "refuse.task")]
pub struct Task {
    pub site: EntityRef<Site>,
    pub score: CanonicalF64,
    pub rank: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "refuse.pin", scope = home)]
pub struct Pin {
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
#[worth(query = "refuse.counted", from = Task, filter = "rank + 1")]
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
fn assembly_refuses_one_of_members_that_are_not_aspects() {
    // The derive refuses `one_of(state = [Active, Loose])` at compile time
    // (`Loose` is not a `WorthAspect<Of = Lane>`); assembly refuses the
    // same contradiction in a hand-built declaration.
    const LANE: EntityDecl = EntityDecl::new("refuse.lane", 1, RowScope::Branch)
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
    const UNKNOWN_FIELD: QueryDecl =
        QueryDecl::new("refuse.unknown", "refuse.task").filter("missing > 1");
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
