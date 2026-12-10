//! Assembly refuses a rule that follows a relation the program does not
//! declare, one that does not join the rule's entity to the neighbours'
//! the way it is followed, one reaching into home rows, and one followed
//! the same way twice.

use worth_query_decl::{
    ChangedKey, Error, FieldDecl, Follow, GraphLaw, ProgramDecl, ProgramParts, RelationDecl,
    RuleDecl, Scope, ScopeRows, Value, Violation, WorthEntity, WorthInvariant, WorthRelation,
    WorthRow, WorthSchema,
};

use super::relation_rules::{BlockedBy, Milestone, PartOf, Task, TaskIntegrity};

#[derive(WorthSchema)]
#[worth(entity = "plan.ledger", scope = home)]
pub struct Ledger {
    pub entries: u32,
}

/// A task is billed to a ledger every branch shares.
#[derive(WorthSchema)]
#[worth(relation = "plan.billed_to", from = Task, to = Ledger, cross_context)]
pub struct BilledTo;

/// A relation whose declaration names other endpoints than its types.
pub struct Forged;

impl WorthRow for Forged {
    const NAME: &'static str = "plan.forged";
    const VERSION: u16 = 1;
    const FIELDS: &'static [FieldDecl] = &[];

    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(Vec::new())
    }

    fn from_slots(_: &[Option<Value>]) -> Result<Self, Error> {
        Ok(Self)
    }
}

impl WorthRelation for Forged {
    type From = Task;
    type To = Task;
    const RELATION: RelationDecl =
        RelationDecl::new("plan.forged", 1, "plan.milestone", "plan.task");
}

/// A rule over tasks following `FOLLOWS`, deciding nothing.
pub struct Following<const N: usize>;

macro_rules! following {
    ($n:literal, $name:literal, [$($follow:expr),*]) => {
        impl WorthInvariant for Following<$n> {
            const NAME: &'static str = $name;
            type Entity = Task;
            const FOLLOWS: &'static [Follow<Task>] = &[$($follow),*];

            fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
                Scope::row(changed.entity())
            }

            fn check(_: &Scope<Task>, _: ScopeRows<'_, Task>) -> Result<(), Violation> {
                Ok(())
            }
        }
    };
}

following!(1, "plan.into_home", [Follow::targets::<BilledTo>()]);
following!(
    2,
    "plan.twice",
    [
        Follow::targets::<BlockedBy>(),
        Follow::targets::<BlockedBy>()
    ]
);
following!(3, "plan.forged_rule", [Follow::targets::<Forged>()]);
following!(
    4,
    "plan.both_ways",
    [
        Follow::targets::<BlockedBy>(),
        Follow::sources::<BlockedBy>()
    ]
);

const ENTITIES: &[worth_query_decl::EntityDecl] =
    &[Task::ENTITY, Milestone::ENTITY, Ledger::ENTITY];

fn refused_as(parts: &ProgramParts, item: &str, reason: &str) {
    match ProgramDecl::assemble("plan.program", 1, parts) {
        Err(Error::InvalidDeclaration {
            item: found,
            reason: why,
        }) => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other:?}"),
    }
}

#[test]
fn a_rule_following_declared_relations_both_ways_assembles() {
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(ENTITIES)
        .relations(&[BlockedBy::RELATION, PartOf::RELATION])
        .rules(&[
            RuleDecl::of::<TaskIntegrity>(),
            RuleDecl::of::<Following<4>>(),
        ]);
    ProgramDecl::assemble("plan.program", 1, &PARTS).expect("both follows are declared");
}

#[test]
fn a_rule_following_an_undeclared_relation_is_refused() {
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(ENTITIES)
        .rules(&[RuleDecl::of::<TaskIntegrity>()]);
    match ProgramDecl::assemble("plan.program", 1, &PARTS) {
        Err(Error::Undeclared { by, missing, list }) => {
            assert_eq!(
                (by.as_str(), missing.as_str(), list),
                ("plan.task_integrity", "plan.blocked_by", "relations")
            );
        }
        other => panic!("expected the undeclared relation refused, got {other:?}"),
    }
}

#[test]
fn a_rule_following_into_home_rows_twice_or_across_other_endpoints_is_refused() {
    const HOME: ProgramParts = ProgramParts::new()
        .entities(ENTITIES)
        .relations(&[BilledTo::RELATION])
        .rules(&[RuleDecl::of::<Following<1>>()]);
    refused_as(&HOME, "plan.into_home", "branch rows only");
    const TWICE: ProgramParts = ProgramParts::new()
        .entities(ENTITIES)
        .relations(&[BlockedBy::RELATION])
        .rules(&[RuleDecl::of::<Following<2>>()]);
    refused_as(&TWICE, "plan.twice", "followed the same way twice");
    const FORGED: ProgramParts = ProgramParts::new()
        .entities(ENTITIES)
        .relations(&[Forged::RELATION])
        .rules(&[RuleDecl::of::<Following<3>>()]);
    refused_as(
        &FORGED,
        "plan.forged_rule",
        "does not join `plan.task` to `plan.task`",
    );
    assert!(BilledTo::RELATION.has(GraphLaw::CrossContext));
}
