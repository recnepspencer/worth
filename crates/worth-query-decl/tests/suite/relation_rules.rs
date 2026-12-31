//! Invariants that read along relations: a rule lists the relations it
//! follows, typed by their endpoints, and its check reads each row's
//! neighbours one hop away. A read along a relation the rule does not
//! follow, or past one hop, is refused closed, and the rows a check is
//! handed are admitted against what it follows.

use super::no_lookups;
use worth_query_decl::lowering::{
    ChangedKey, EdgeDirection, Follow, RuleDecl, Value, WorthEntity, WorthInvariant, WorthRelation,
    WorthRow,
};
use worth_query_decl::{
    lowering::ChangedRow, lowering::FieldDecl, lowering::RelationDecl, lowering::StoredRow,
    BoundedString, EntityId, Error, Scope, ScopeKey, ScopeRows, Violation, WorthEntity,
};

#[derive(WorthEntity)]
#[worth(name = "plan.task")]
pub struct Task {
    pub title: BoundedString<32>,
    pub done: bool,
}

/// A task waits on the tasks it is blocked by.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.blocked_by", from = Task, to = Task)]
pub struct BlockedBy;

#[derive(WorthEntity)]
#[worth(name = "plan.milestone")]
pub struct Milestone {
    pub reached: bool,
}

/// A task counts toward the milestones it is part of.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.part_of", from = Task, to = Milestone)]
pub struct PartOf;

/// No done task has a blocker that is not done.
pub struct TaskIntegrity;

impl ::worth_query_decl::__macro::WorthDeclaration for TaskIntegrity {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for TaskIntegrity {
    const NAME: &'static str = "plan.task_integrity";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] =
        &[worth_query_decl::lowering::FollowPath::targets::<BlockedBy>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            let blockers =
                task.reached(worth_query_decl::lowering::FollowPath::targets::<BlockedBy>())?;
            if task.get(Task::DONE)? && blockers.any(|b| Ok(!b.get(Task::DONE)?))? {
                return Err(Violation::new("a done task has an open blocker"));
            }
        }
        Ok(())
    }
}

/// A reached milestone has at least two tasks, all done: it follows its
/// tasks back along `PartOf`, then (refused) their blockers.
pub struct MilestoneReached;

impl ::worth_query_decl::__macro::WorthDeclaration for MilestoneReached {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for MilestoneReached {
    const NAME: &'static str = "plan.milestone_reached";
    type Entity = Milestone;
    const FOLLOWS: &'static [Follow<Milestone>] =
        &[worth_query_decl::lowering::FollowPath::sources::<PartOf>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Milestone>) -> Scope<Milestone> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Milestone>, rows: ScopeRows<'_, Milestone>) -> Result<(), Violation> {
        for milestone in rows
            .iter()
            .filter(|m| matches!(m.get(Milestone::REACHED), Ok(true)))
        {
            let tasks =
                milestone.reached(worth_query_decl::lowering::FollowPath::sources::<PartOf>())?;
            if tasks.len() < 2 || tasks.any(|t| Ok(!t.get(Task::DONE)?))? {
                return Err(Violation::new("a reached milestone has an open task"));
            }
            for task in tasks.iter() {
                task.reached(worth_query_decl::lowering::FollowPath::targets::<BlockedBy>())?;
            }
        }
        Ok(())
    }
}

/// Reads its blockers' blocked-by sources without following them.
pub struct ReadsUnfollowed;

impl ::worth_query_decl::__macro::WorthDeclaration for ReadsUnfollowed {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for ReadsUnfollowed {
    const NAME: &'static str = "plan.reads_unfollowed";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] =
        &[worth_query_decl::lowering::FollowPath::targets::<BlockedBy>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            task.reached(worth_query_decl::lowering::FollowPath::sources::<BlockedBy>())?;
        }
        Ok(())
    }
}

/// A relation outside the program that borrows `BlockedBy`'s persisted
/// name but points tasks at milestones.
pub struct SpoofedBlockedBy;

impl WorthRow for SpoofedBlockedBy {
    type Kind = ();
    const ROW_NAME: &'static str = "plan.blocked_by";
    const VERSION: u16 = 1;
    const FIELDS: &'static [FieldDecl] = &[];

    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(Vec::new())
    }

    fn from_slots(_: &[Option<Value>]) -> Result<Self, Error> {
        Ok(Self)
    }
}

impl WorthRelation for SpoofedBlockedBy {
    type From = Task;
    type To = Milestone;
    const RELATION: RelationDecl =
        RelationDecl::new("plan.blocked_by", 1, "plan.task", "plan.milestone");
}

/// Follows `BlockedBy`, then reads its neighbours through the spoof.
pub struct ReadsSpoofed;

impl ::worth_query_decl::__macro::WorthDeclaration for ReadsSpoofed {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for ReadsSpoofed {
    const NAME: &'static str = "plan.reads_spoofed";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] =
        &[worth_query_decl::lowering::FollowPath::targets::<BlockedBy>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            task.reached(worth_query_decl::lowering::FollowPath::targets::<
                SpoofedBlockedBy,
            >())?;
        }
        Ok(())
    }
}

const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);

fn task(slot: u64, done: bool) -> StoredRow {
    let id = EntityId::new(Task::ENTITY.table(), slot, 0);
    let title = Some(Value::text(format!("task {slot}")));
    StoredRow::new(id, SCOPE, vec![title, Some(Value::Bool(done))])
}

fn milestone(slot: u64, reached: bool) -> StoredRow {
    let id = EntityId::new(Milestone::ENTITY.table(), slot, 0);
    StoredRow::new(id, SCOPE, vec![Some(Value::Bool(reached))])
}

/// `rule` over `row`, the scope chosen from its own key.
fn decide(rule: RuleDecl, row: StoredRow) -> Result<(), Error> {
    let scope = rule.prepare(&ChangedRow::new(row.entity(), SCOPE))?;
    rule.check(scope, &[row], no_lookups())
}

fn refused(outcome: Result<(), Error>, rule: &str, says: &str) {
    match outcome {
        Err(Error::RuleViolated { rule: by, message }) => {
            assert_eq!(by, rule);
            assert!(message.contains(says), "`{message}` should say `{says}`");
        }
        other => panic!("expected `{rule}` to refuse, got {other:?}"),
    }
}

#[test]
fn a_rule_lists_each_relation_it_follows_with_the_neighbours_entity() {
    let follows = RuleDecl::of::<TaskIntegrity>().follows();
    let [follow] = follows.as_slice() else {
        panic!("one follow, got {follows:?}");
    };
    let hops: Vec<_> = follow.hops().collect();
    assert_eq!(hops.len(), 1, "one hop");
    assert_eq!(hops[0].relation(), "plan.blocked_by");
    assert_eq!(hops[0].direction(), EdgeDirection::Out);
    assert_eq!(
        (follow.neighbor(), follow.neighbor_table()),
        ("plan.task", Task::ENTITY.table())
    );
    let back = RuleDecl::of::<MilestoneReached>().follows();
    let first = back[0].hops().next().map(|hop| hop.direction());
    assert_eq!(first, Some(EdgeDirection::In));
    assert_eq!(back[0].neighbor(), "plan.task");
}

#[test]
fn a_done_task_with_an_open_blocker_is_refused() {
    let rule = RuleDecl::of::<TaskIntegrity>();
    let blocked = |done, blockers| task(1, done).with_neighbors(vec![blockers]);
    decide(rule, blocked(true, vec![task(2, true), task(3, true)])).unwrap();
    decide(rule, blocked(false, vec![task(2, false)])).unwrap();
    decide(rule, blocked(true, vec![])).unwrap();
    refused(
        decide(rule, blocked(true, vec![task(2, true), task(3, false)])),
        "plan.task_integrity",
        "a done task has an open blocker",
    );
}

#[test]
fn neighbour_counts_and_fields_decide_an_incoming_follow() {
    let rule = RuleDecl::of::<MilestoneReached>();
    let reached = |tasks| milestone(9, true).with_neighbors(vec![tasks]);
    refused(
        decide(rule, reached(vec![task(1, true)])),
        "plan.milestone_reached",
        "open task",
    );
    refused(
        decide(rule, reached(vec![task(1, true), task(2, false)])),
        "plan.milestone_reached",
        "open task",
    );
    decide(rule, milestone(9, false).with_neighbors(vec![vec![]])).unwrap();
}

#[test]
fn a_read_along_an_unfollowed_relation_or_past_one_hop_is_refused_closed() {
    let unfollowed = task(1, true).with_neighbors(vec![vec![task(2, true)]]);
    refused(
        decide(RuleDecl::of::<ReadsUnfollowed>(), unfollowed),
        "plan.reads_unfollowed",
        "without following it",
    );
    let both_done = milestone(9, true).with_neighbors(vec![vec![task(1, true), task(2, true)]]);
    refused(
        decide(RuleDecl::of::<MilestoneReached>(), both_done),
        "plan.milestone_reached",
        "`plan.blocked_by` Out without following it",
    );
}

#[test]
fn rows_are_admitted_against_the_relations_the_rule_follows() {
    let rule = RuleDecl::of::<TaskIntegrity>();
    let arity = |outcome: Result<(), Error>| {
        assert!(
            matches!(
                outcome,
                Err(Error::Value(
                    worth_query_decl::lowering::ValueError::SchemaMismatch { .. }
                ))
            ),
            "{outcome:?}"
        );
    };
    arity(decide(rule, task(1, true)));
    arity(decide(
        rule,
        task(1, true).with_neighbors(vec![vec![], vec![]]),
    ));
    arity(decide(
        rule,
        task(1, true).with_neighbors(vec![vec![milestone(2, true)]]),
    ));
    let deep = task(2, true).with_neighbors(vec![vec![task(3, true)]]);
    arity(decide(rule, task(1, true).with_neighbors(vec![vec![deep]])));
    let short = StoredRow::new(EntityId::new(Task::ENTITY.table(), 2, 0), SCOPE, vec![]);
    arity(decide(
        rule,
        task(1, true).with_neighbors(vec![vec![short]]),
    ));
}

#[test]
fn a_same_named_relation_reaching_another_entity_is_refused_closed() {
    let blocked = task(1, true).with_neighbors(vec![vec![task(2, true)]]);
    refused(
        decide(RuleDecl::of::<ReadsSpoofed>(), blocked),
        "plan.reads_spoofed",
        "`plan.blocked_by` Out without following it",
    );
}
