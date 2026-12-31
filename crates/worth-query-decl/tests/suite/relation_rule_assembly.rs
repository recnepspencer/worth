//! Assembly refuses a rule that follows a relation the program does not
//! declare, one that does not join the rule's entity to the neighbours'
//! the way it is followed, one reaching into home rows or into rows laid
//! out otherwise than the program declares, and one followed the same way
//! twice.

use worth_query_decl::{
    lowering::DisclosedField, lowering::FieldDecl, lowering::GraphLaw, lowering::Openness,
    lowering::ProgramParts, lowering::RelationDecl, lowering::RowScope, worth_program,
    BranchAuthorization, ChangedKey, EntityDecl, Error, Follow, ProgramDecl, RebacPolicy, RuleDecl,
    Scope, ScopeRows, TableId, Value, Violation, Watch, WorthEntity, WorthInvariant, WorthRelation,
    WorthRow, WorthRule,
};

use super::relation_rules::{BlockedBy, Milestone, PartOf, Task, TaskIntegrity};

#[derive(WorthEntity)]
#[worth(name = "plan.ledger", scope = home)]
pub struct Ledger {
    pub entries: u32,
}

/// A task is billed to a ledger every branch shares.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.billed_to", from = Task, to = Ledger, cross_context)]
pub struct BilledTo;

/// A relation whose declaration names other endpoints than its types.
pub struct Forged;

impl WorthRow for Forged {
    type Kind = ();
    const ROW_NAME: &'static str = "plan.forged";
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

/// A task entity named like the program's but placed in another table.
pub struct MisplacedTask;

impl WorthRow for MisplacedTask {
    type Kind = ();
    const ROW_NAME: &'static str = "plan.task";
    const VERSION: u16 = 1;
    const FIELDS: &'static [FieldDecl] = Task::FIELDS;

    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(Vec::new())
    }

    fn from_slots(_: &[Option<Value>]) -> Result<Self, Error> {
        Ok(Self)
    }
}

impl WorthEntity for MisplacedTask {
    type Profile = worth_query_decl::lowering::Ordinary;
    type Origin = worth_query_decl::lowering::Authored;
    const ENTITY: EntityDecl =
        EntityDecl::new("plan.task", TableId::new(9_999), 1, RowScope::Branch);
    type View = ();
    type Openness = Openness<true>;

    fn view(_: &[Option<DisclosedField>]) -> Result<(), Error> {
        Ok(())
    }
}

/// `plan.milestone` in its own table but with its field named otherwise.
#[derive(WorthEntity)]
#[worth(name = "plan.milestone")]
pub struct RenamedMilestone {
    pub achieved: bool,
}

/// Tasks counting toward milestones laid out as `RenamedMilestone`.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.counts_toward", from = Task, to = RenamedMilestone)]
pub struct CountsToward;

/// Tasks pointing at the misplaced task table.
pub struct Misplaced;

impl WorthRow for Misplaced {
    type Kind = ();
    const ROW_NAME: &'static str = "plan.misplaced";
    const VERSION: u16 = 1;
    const FIELDS: &'static [FieldDecl] = &[];

    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(Vec::new())
    }

    fn from_slots(_: &[Option<Value>]) -> Result<Self, Error> {
        Ok(Self)
    }
}

impl WorthRelation for Misplaced {
    type From = Task;
    type To = MisplacedTask;
    const RELATION: RelationDecl = RelationDecl::new("plan.misplaced", 1, "plan.task", "plan.task");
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

following!(
    1,
    "plan.into_home",
    [worth_query_decl::FollowPath::targets::<BilledTo>().follow()]
);
following!(
    2,
    "plan.twice",
    [
        worth_query_decl::FollowPath::targets::<BlockedBy>().follow(),
        worth_query_decl::FollowPath::targets::<BlockedBy>().follow()
    ]
);
following!(
    3,
    "plan.forged_rule",
    [worth_query_decl::FollowPath::targets::<Forged>().follow()]
);
following!(
    5,
    "plan.misplaced_rule",
    [worth_query_decl::FollowPath::targets::<Misplaced>().follow()]
);
following!(
    6,
    "plan.renamed_rule",
    [worth_query_decl::FollowPath::targets::<CountsToward>().follow()]
);
following!(
    4,
    "plan.both_ways",
    [
        worth_query_decl::FollowPath::targets::<BlockedBy>().follow(),
        worth_query_decl::FollowPath::sources::<BlockedBy>().follow()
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
    const PARTS: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[BlockedBy::RELATION, PartOf::RELATION],
        rules: &[
            RuleDecl::of::<TaskIntegrity>(),
            RuleDecl::of::<Following<4>>(),
        ],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("plan.program", 1, &PARTS).expect("both follows are declared");
}

#[test]
fn a_rule_following_an_undeclared_relation_is_refused() {
    const PARTS: ProgramParts = ProgramParts {
        entities: ENTITIES,
        rules: &[RuleDecl::of::<TaskIntegrity>()],
        ..ProgramParts::EMPTY
    };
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
    const HOME: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[BilledTo::RELATION],
        rules: &[RuleDecl::of::<Following<1>>()],
        ..ProgramParts::EMPTY
    };
    refused_as(&HOME, "plan.into_home", "branch rows only");
    const TWICE: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[BlockedBy::RELATION],
        rules: &[RuleDecl::of::<Following<2>>()],
        ..ProgramParts::EMPTY
    };
    refused_as(&TWICE, "plan.twice", "followed the same way twice");
    const FORGED: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[Forged::RELATION],
        rules: &[RuleDecl::of::<Following<3>>()],
        ..ProgramParts::EMPTY
    };
    refused_as(
        &FORGED,
        "plan.forged_rule",
        "does not join `plan.task` to `plan.task`",
    );
    assert!(BilledTo::RELATION.has(GraphLaw::CrossContext));
}

#[test]
fn a_rule_reaching_rows_laid_out_otherwise_than_the_program_declares_is_refused() {
    const MISPLACED: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[Misplaced::RELATION],
        rules: &[RuleDecl::of::<Following<5>>()],
        ..ProgramParts::EMPTY
    };
    refused_as(&MISPLACED, "plan.misplaced_rule", "declared otherwise");
    assert_eq!(RenamedMilestone::ENTITY.table(), Milestone::ENTITY.table());
    const RENAMED: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[CountsToward::RELATION],
        rules: &[RuleDecl::of::<Following<6>>()],
        ..ProgramParts::EMPTY
    };
    refused_as(&RENAMED, "plan.renamed_rule", "declared otherwise");
}

// All programs have a valid first watch. Change only the second input.
macro_rules! declaration {
    ($watch:expr, $reads:expr) => {{
        struct Changes;
        impl WorthRule for Changes {
            const RULE: RuleDecl = RuleDecl::changes(
                "plan.changes",
                &[Watch::rows::<Task>(), $watch],
                $reads,
                |_| Ok(()),
            );
        }
        worth_program! {
            struct Plan;
            name: "plan.program",
            entities: [Task, Ledger],
            rules: [Changes],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
        ProgramDecl::of::<Plan>()
    }};
}

#[test]
fn changed_row_rules_require_every_watched_table_to_be_registered() {
    assert!(matches!(
        declaration!(Watch::rows::<Milestone>(), &[]),
        Err(Error::Undeclared { by, missing, list: "entities" })
            if by == "plan.changes" && missing == "plan.milestone"
    ));
}

#[test]
fn changed_row_rules_require_exact_branch_entities_for_watches_and_reads() {
    declaration!(Watch::rows::<Task>(), &[Task::ENTITY]).unwrap();
    for result in [
        declaration!(Watch::rows::<Ledger>(), &[]),
        declaration!(Watch::rows::<Task>(), &[Ledger::ENTITY]),
        declaration!(Watch::rows::<MisplacedTask>(), &[]),
        declaration!(Watch::rows::<Task>(), &[MisplacedTask::ENTITY]),
    ] {
        assert!(
            matches!(result, Err(Error::InvalidDeclaration { item, .. }) if item == "plan.changes")
        );
    }
}

#[test]
fn changed_links_require_the_declared_relation_and_exact_branch_endpoints() {
    const BASE: ProgramParts = ProgramParts {
        entities: ENTITIES,
        relations: &[
            PartOf::RELATION,
            Forged::RELATION,
            Misplaced::RELATION,
            BilledTo::RELATION,
        ],
        ..ProgramParts::EMPTY
    };
    const VALID: ProgramParts = ProgramParts {
        rules: &[RuleDecl::changes(
            "plan.changes",
            &[Watch::links::<PartOf>()],
            &[Task::ENTITY, Milestone::ENTITY],
            |_| Ok(()),
        )],
        ..BASE
    };
    ProgramDecl::assemble("plan.program", 1, &VALID).unwrap();
    const FORGED: ProgramParts = ProgramParts {
        rules: &[RuleDecl::changes(
            "plan.changes",
            &[Watch::links::<Forged>()],
            &[],
            |_| Ok(()),
        )],
        ..BASE
    };
    const MISPLACED: ProgramParts = ProgramParts {
        rules: &[RuleDecl::changes(
            "plan.changes",
            &[Watch::links::<Misplaced>()],
            &[],
            |_| Ok(()),
        )],
        ..BASE
    };
    const HOME: ProgramParts = ProgramParts {
        rules: &[RuleDecl::changes(
            "plan.changes",
            &[Watch::links::<BilledTo>()],
            &[],
            |_| Ok(()),
        )],
        ..BASE
    };
    const DIFFERENT: ProgramParts = ProgramParts {
        relations: &[PartOf::RELATION.laws(&[GraphLaw::CrossContext])],
        ..VALID
    };
    for parts in [FORGED, MISPLACED, HOME, DIFFERENT] {
        assert!(matches!(ProgramDecl::assemble("plan.program", 1, &parts),
            Err(Error::InvalidDeclaration { item, .. }) if item == "plan.changes"));
    }
}
