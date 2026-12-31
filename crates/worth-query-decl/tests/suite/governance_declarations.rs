//! A review program declares its governance beside its rows: an external
//! payout action with step-up authentication, observational and seeded
//! producers, a conflict-of-interest relation, and
//! branch protection by name and prefix.

use worth_query_decl::{
    lowering::BranchPattern, lowering::ProgramParts, lowering::RelationDecl,
    lowering::Reproducibility, worth_program, Ability, AuthChallengePolicy, BoundedString,
    BranchAuthorization, BranchProtection, EffectPosture, EntityRef, Error, ProgramDecl,
    RebacPolicy, Timestamp, WorthAbilities, WorthAction, WorthBranch, WorthEntity, WorthProducer,
    WorthProgram, WorthRelation,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "review.abilities")]
pub enum ReviewAbility {
    Score,
}

#[derive(WorthEntity)]
#[worth(name = "review.person", scope = home)]
pub struct Person {
    pub name: BoundedString<64>,
}

#[derive(WorthEntity)]
#[worth(name = "review.paper")]
pub struct Paper {
    pub title: BoundedString<128>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "review.authored", from = Paper, to = Person, cross_context,
        deny_on(Approve, ReviewAbility::Score))]
pub struct Authored {
    pub since: Timestamp,
    pub until: Option<Timestamp>,
}

#[derive(WorthAction)]
#[worth(name = "review.pay_honorarium", writes(Paper), effect = external,
        fresh_auth(max_age_secs = 300, single_use))]
pub struct PayHonorarium {
    pub paper: EntityRef<Paper>,
}

#[derive(WorthAction)]
#[worth(name = "review.retitle", writes(Paper), effect = pure)]
pub struct Retitle {
    pub paper: EntityRef<Paper>,
    pub title: BoundedString<128>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "review.exchange_rate", question = worth_query_decl::EntityRef<Paper>, output = u64, reproducibility = observational, reads(Paper::TITLE))]
pub struct ExchangeRate;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "review.sample", output = u64, question = worth_query_decl::EntityRef<Paper>, require_fresh_occurrence, reads(Paper::TITLE))]
pub struct Sample;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "review.count", question = worth_query_decl::EntityRef<Paper>, output = u64, reads(Paper::TITLE))]
pub struct Count;

#[derive(WorthBranch)]
#[worth(
    name = "main",
    forbid_direct_writes,
    forbid_delete,
    require_distinct_approver
)]
pub struct Main;

#[derive(WorthBranch)]
#[worth(
    prefix = "control/",
    forbid_merge_as_source,
    forbid_merge_into,
    forbid_branch_from
)]
pub struct Control;

#[derive(WorthBranch)]
#[worth(prefix = "control/shared/", share_workspace)]
pub struct SharedControl;

worth_program! {
    pub struct Review;
    name: "review.board", entities: [Person, Paper], relations: [Authored],
    actions: [PayHonorarium, Retitle], recipes: [ExchangeRate, Sample, Count],
    abilities: [ReviewAbility], branches: [Main, Control, SharedControl],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn governance_actions_declare_effect_posture_and_step_up() {
    let pay = PayHonorarium::ACTION;
    assert_eq!(pay.effect(), EffectPosture::ExternalEffect);
    assert_eq!(
        pay.fresh_auth_policy(),
        Some(AuthChallengePolicy::new(300_000_000).single_use())
    );
    assert_eq!(Retitle::ACTION.effect(), EffectPosture::Pure);
    assert_eq!(Retitle::ACTION.fresh_auth_policy(), None);
}

#[test]
fn governance_producers_declare_reproducibility_and_fresh_occurrence() {
    let observed = ExchangeRate::PRODUCER;
    assert_eq!(
        observed.reproducibility_posture(),
        Reproducibility::Observational
    );
    assert!(
        observed.requires_fresh_occurrence(),
        "observations are never silently reused"
    );
    assert_eq!(
        Sample::PRODUCER.reproducibility_posture(),
        Reproducibility::Exact
    );
    assert!(Sample::PRODUCER.requires_fresh_occurrence());
    assert_eq!(
        Count::PRODUCER.reproducibility_posture(),
        Reproducibility::Exact
    );
    assert!(!Count::PRODUCER.requires_fresh_occurrence());
}

#[test]
fn governance_relation_conflicts_join_the_program_policy() {
    let program = ProgramDecl::of::<Review>().expect("the program assembles");
    let authored = Authored::RELATION;
    let withheld = authored.denied_rights();
    assert!(
        withheld.contains(Ability::Approve) && withheld.contains(ReviewAbility::Score.ability())
    );
    assert!(!withheld.contains(Ability::Read));
    let governed = program.governed(&Review::authorization());
    assert_eq!(
        governed.policy().conflict_rules(),
        [(authored.kind(), withheld)]
    );
    assert!(Review::authorization().policy().conflict_rules().is_empty());
}

#[test]
fn governance_branch_rules_pick_the_most_specific_protection() {
    let program = ProgramDecl::of::<Review>().expect("the program assembles");
    let main = program.protection_for("main");
    assert!(
        main.forbids_direct_writes() && main.forbids_delete() && main.requires_distinct_approver()
    );
    let control = program.protection_for("control/billing");
    assert!(control.forbids_merge_as_source() && control.forbids_branch_from());
    assert!(!control.shares_workspace());
    let shared = program.protection_for("control/shared/ops");
    assert!(shared.shares_workspace() && !shared.forbids_merge_as_source());
    assert_eq!(program.protection_for("mainline"), BranchProtection::open());
    assert_eq!(Control::RULE.pattern(), BranchPattern::Prefix("control/"));
}

fn refusal(parts: &ProgramParts) -> String {
    ProgramDecl::assemble("review.refused", 1, parts)
        .expect_err("assembly refuses")
        .to_string()
}

#[test]
fn governance_refuses_undeclared_conflicts_and_repeated_branch_rules() {
    const BARE: ProgramParts = ProgramParts {
        entities: &[Person::ENTITY, Paper::ENTITY],
        ..ProgramParts::EMPTY
    };
    const ROWS: ProgramParts = ProgramParts {
        abilities: &[ReviewAbility::ABILITIES],
        ..BARE
    };
    assert!(ProgramDecl::assemble(
        "review.ok",
        1,
        &ProgramParts {
            relations: &[Authored::RELATION],
            ..ROWS
        }
    )
    .is_ok());
    let undeclared = refusal(&ProgramParts {
        relations: &[Authored::RELATION],
        ..BARE
    });
    let score = ReviewAbility::Score.ability();
    assert!(
        undeclared.contains(&format!("`review.authored` refers to `{score}`")),
        "{undeclared}"
    );
    let repeated = refusal(&ProgramParts {
        branches: &[Control::RULE, Control::RULE],
        ..ROWS
    });
    assert!(repeated.contains("cover the same branches"));
}

/// Conflict rules are keyed by relationship kind, so two relations whose
/// names hash to one kind would share each other's rules. These two names
/// collide in the 32-bit SHA-256 table derivation (both 0xd12e66c3).
#[test]
fn governance_refuses_relations_whose_names_share_a_relationship_kind() {
    const FIRST: RelationDecl =
        RelationDecl::new("graph.edge_5502", 1, "review.paper", "review.paper");
    const SECOND: RelationDecl =
        RelationDecl::new("graph.edge_149635", 1, "review.paper", "review.paper");
    assert_eq!(FIRST.kind(), SECOND.kind());
    const PAPERS: ProgramParts = ProgramParts {
        entities: &[Paper::ENTITY],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble(
        "review.ok",
        1,
        &ProgramParts {
            relations: &[FIRST],
            ..PAPERS
        }
    )
    .is_ok());
    let collision = ProgramDecl::assemble(
        "review.refused",
        1,
        &ProgramParts {
            relations: &[FIRST, SECOND],
            ..PAPERS
        },
    );
    assert_eq!(
        collision.unwrap_err(),
        Error::TableCollision {
            first: "graph.edge_5502".into(),
            second: "graph.edge_149635".into(),
        }
    );
}
