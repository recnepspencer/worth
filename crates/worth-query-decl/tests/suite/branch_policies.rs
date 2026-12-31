//! A program declares branch policies beside its branch rules: gates whose
//! expressions admit over an entity's fields, approval rules whose
//! triggers read only open fields and whose abilities are declared, and
//! manual fields whose conditions admit over their kind. Assembly refuses
//! every policy, gate, rule and manual field that would not lower.

use std::num::NonZeroU8;

use worth_query_decl::{
    lowering::BranchPattern, lowering::BranchRuleDecl, lowering::FieldDecl, lowering::MergeLaw,
    lowering::ProgramParts, worth_program, Ability, ApprovalRule, ApprovalTrigger, BoundedString,
    BranchAuthorization, BranchGateDecl, BranchPolicyDecl, BranchProtection, InvariantScope,
    Landing, ProgramDecl, QuorumExpr, RebacPolicy, WorthAbilities, WorthBranch, WorthBranchPolicy,
    WorthEntity, WorthRow,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "shop.abilities")]
pub enum ShopAbility {
    Pricing,
    Override,
}

#[derive(WorthEntity)]
#[worth(name = "shop.item")]
pub struct Item {
    pub name: BoundedString<64>,
    #[worth(manual_when = "theirs < ours", resolved_by = ShopAbility::Pricing)]
    pub price: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

fn whole(_: &Landing) -> InvariantScope {
    InvariantScope::Table
}

const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: match NonZeroU8::new(2) {
        Some(two) => two,
        None => panic!("two is not zero"),
    },
    ability: Ability::Approve,
    distinct_from_authors: true,
};

const PRICED: BranchGateDecl =
    BranchGateDecl::expression::<Item>("shop.priced", whole, "price >= 0")
        .bypassable_by(ShopAbility::Override.id());
const REPRICED: ApprovalRule =
    ApprovalRule::new("shop.repriced", ApprovalTrigger::field(Item::PRICE), TWO);

pub struct Release;

impl WorthBranchPolicy for Release {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("shop.release", &[PRICED], &[REPRICED]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Release, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct Shop;
    name: "shop", entities: [Item], abilities: [ShopAbility], branches: [Main],
    policies: [Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_branch_rule_naming_a_policy_governs_its_branches_by_it() {
    let program = ProgramDecl::of::<Shop>().expect("the program assembles");
    let condition = program.manual_condition("shop.item", 1).unwrap();
    let low = worth_query_decl::Value::Int(1);
    let high = worth_query_decl::Value::Int(2);
    assert!(condition.escalates([Some(&low), Some(&high), Some(&low)]));
    assert!(!condition.escalates([Some(&low), Some(&low), Some(&high)]));
    assert!(program.gate("shop.release", "shop.priced").is_some());
    let main = program.protection_for("main");
    assert_eq!(main.policy(), Some(Release::POLICY.id()));
    assert_eq!(program.protection_for("feature"), BranchProtection::open());
    assert_ne!(PRICED.id().get(), REPRICED.id().get());
}

#[test]
fn a_manual_field_carries_its_condition_and_resolving_ability() {
    let price: &FieldDecl = &Item::FIELDS[1];
    assert_eq!(price.shape().merge(), MergeLaw::Manual);
    assert_eq!(price.shape().manual_condition(), Some("theirs < ours"));
    assert_eq!(
        price.shape().resolution_ability(),
        Some(ShopAbility::Pricing.id())
    );
    assert_eq!(Item::FIELDS[0].shape().merge(), MergeLaw::ThreeWay);
}

fn refusal(parts: &ProgramParts) -> String {
    ProgramDecl::assemble("shop.refused", 1, parts)
        .expect_err("assembly refuses")
        .to_string()
}

const ITEMS: ProgramParts = ProgramParts {
    entities: &[Item::ENTITY],
    abilities: &[ShopAbility::ABILITIES],
    ..ProgramParts::EMPTY
};

#[test]
fn a_branch_rule_naming_an_undeclared_policy_is_refused() {
    let refused = refusal(&ProgramParts {
        branches: &[Main::RULE],
        ..ITEMS
    });
    assert!(refused.contains("shop.release"), "{refused}");
}

#[test]
fn a_policy_asking_for_approvals_must_close_its_branch_to_direct_writes() {
    const fn main(protection: BranchProtection) -> BranchRuleDecl {
        BranchRuleDecl::new(BranchPattern::Exact("main"), protection).policy("shop.release")
    }
    const OPEN: BranchRuleDecl = main(BranchProtection::open());
    const MERGES_ONLY: BranchRuleDecl = main(BranchProtection::open().forbid_direct_writes());
    let refused = refusal(&ProgramParts {
        branches: &[OPEN],
        policies: &[Release::POLICY],
        ..ITEMS
    });
    assert!(
        refused.contains("must also forbid direct writes"),
        "{refused}"
    );
    // Gates judge a direct write too, so a policy of gates alone leaves
    // its branch open to them.
    const GATED: BranchPolicyDecl = BranchPolicyDecl::new("shop.release", &[PRICED], &[]);
    for safe in [
        ProgramParts {
            branches: &[MERGES_ONLY],
            policies: &[Release::POLICY],
            ..ITEMS
        },
        ProgramParts {
            branches: &[OPEN],
            policies: &[GATED],
            ..ITEMS
        },
    ] {
        ProgramDecl::assemble("shop.reviewed", 1, &safe).unwrap();
    }
}

#[test]
fn a_gate_whose_expression_does_not_admit_is_refused() {
    const BROKEN: BranchGateDecl =
        BranchGateDecl::expression::<Item>("shop.broken", whole, "price +");
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("shop.p", &[BROKEN], &[]);
    let refused = refusal(&ProgramParts {
        policies: &[POLICY],
        ..ITEMS
    });
    assert!(refused.contains("shop.broken"), "{refused}");
    const UNTYPED: BranchGateDecl =
        BranchGateDecl::expression::<Item>("shop.untyped", whole, "price + 1");
    const BOOLEAN: BranchPolicyDecl = BranchPolicyDecl::new("shop.p", &[UNTYPED], &[]);
    let refused = refusal(&ProgramParts {
        policies: &[BOOLEAN],
        ..ITEMS
    });
    assert!(refused.contains("shop.untyped"), "{refused}");
}

#[test]
fn a_bypass_or_quorum_ability_the_program_does_not_declare_is_refused() {
    const BARE: ProgramParts = ProgramParts {
        entities: &[Item::ENTITY],
        ..ProgramParts::EMPTY
    };
    let refused = refusal(&ProgramParts {
        policies: &[Release::POLICY],
        ..BARE
    });
    let undeclared = [ShopAbility::Pricing, ShopAbility::Override];
    assert!(
        undeclared
            .iter()
            .any(|ability| refused.contains(&ability.ability().to_string())),
        "{refused}"
    );
}

#[test]
fn an_approval_trigger_on_a_withheld_field_is_refused() {
    const COSTED: ApprovalRule =
        ApprovalRule::new("shop.costed", ApprovalTrigger::field(Item::COST), TWO);
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("shop.p", &[], &[COSTED]);
    let refused = refusal(&ProgramParts {
        policies: &[POLICY],
        ..ITEMS
    });
    assert!(refused.contains("withheld value"), "{refused}");
}

#[test]
fn a_gate_and_rule_sharing_a_name_and_two_same_named_policies_are_refused() {
    const CLASH: ApprovalRule = ApprovalRule::new("shop.priced", ApprovalTrigger::Always, TWO);
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("shop.p", &[PRICED], &[CLASH]);
    let refused = refusal(&ProgramParts {
        policies: &[POLICY],
        ..ITEMS
    });
    assert!(refused.contains("declared twice"), "{refused}");
    let refused = refusal(&ProgramParts {
        policies: &[Release::POLICY, Release::POLICY],
        ..ITEMS
    });
    assert!(refused.contains("shop.release"), "{refused}");
}

#[test]
fn a_manual_condition_that_is_not_boolean_is_refused() {
    const PRICE: FieldDecl = Item::FIELDS[1].manual_when("ours + 1");
    const FIELDS: [FieldDecl; 3] = [Item::FIELDS[0], PRICE, Item::FIELDS[2]];
    const ENTITY: worth_query_decl::EntityDecl = Item::ENTITY.fields(&FIELDS);
    const PARTS: ProgramParts = ProgramParts {
        entities: &[ENTITY],
        abilities: &[ShopAbility::ABILITIES],
        ..ProgramParts::EMPTY
    };
    let refused = refusal(&PARTS);
    assert!(refused.contains("price"), "{refused}");
}

#[test]
fn action_quorums_and_bypasses_validate_every_custom_ability() {
    use worth_query_decl::{lowering::ActionDecl, lowering::ActionWrite, AbilityId, Error};
    const UNDECLARED: AbilityId = AbilityId::named("shop.unknown", "override");
    const UNKNOWN: QuorumExpr = QuorumExpr::AtLeast {
        count: NonZeroU8::MIN,
        ability: Ability::Custom(UNDECLARED),
        distinct_from_authors: false,
    };
    const EDIT: ActionDecl =
        ActionDecl::new("shop.edit", 1).writes(&[ActionWrite::Row("shop.item")]);
    #[derive(worth_query_decl::WorthApprovalCase)]
    #[worth(name = "shop.offer", subject = Item, output = Item, reads(Item::PRICE))]
    struct Offer;
    const NESTED: ActionDecl = EDIT.quorum::<Offer>(QuorumExpr::Any(&[TWO, UNKNOWN]));
    const BYPASS: ActionDecl = EDIT.branch_quorum(TWO).bypassable_by(UNDECLARED);
    for parts in [
        ProgramParts {
            actions: &[NESTED],
            ..ITEMS
        },
        ProgramParts {
            actions: &[BYPASS],
            ..ITEMS
        },
    ] {
        assert!(matches!(
            ProgramDecl::assemble("shop", 1, &parts),
            Err(Error::Undeclared { by, list: "abilities", .. }) if by == "shop.edit"
        ));
    }
}

#[test]
fn approval_case_reads_must_belong_to_the_program() {
    use worth_query_decl::{lowering::ActionDecl, lowering::ActionWrite, Error};
    #[derive(WorthEntity)]
    #[worth(name = "shop.quote")]
    struct Quote {
        price: i64,
    }

    #[derive(worth_query_decl::WorthApprovalCase)]
    #[worth(name = "shop.quoted", subject = Quote, output = Quote, reads(Quote::PRICE))]
    struct Quoted;
    const EDIT: ActionDecl = ActionDecl::new("shop.edit", 1)
        .writes(&[ActionWrite::Row("shop.item")])
        .quorum::<Quoted>(TWO);
    assert!(matches!(
        ProgramDecl::assemble("shop", 1, &ProgramParts { actions: &[EDIT], ..ITEMS }),
        Err(Error::Undeclared { by, missing, .. }) if by == "shop.quoted" && missing == "shop.quote"
    ));
}
