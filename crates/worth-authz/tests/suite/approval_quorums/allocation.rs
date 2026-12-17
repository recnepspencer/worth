//! Slot allocation under overlapping abilities and nested groups.
use super::*;
use worth_authz::ApprovalClause;

const ONE: NonZeroU8 = NonZeroU8::MIN;
const QA: EntityId = EntityId::new(worth_id::TableId::new(100), 11, 0);
const LEAD: EntityId = EntityId::new(worth_id::TableId::new(100), 12, 0);

fn progress_on(
    target: &FactWorld,
    source: &FactWorld,
    rule: QuorumExpr,
    voters: &[u64],
    authors: &AuthorSet,
) -> QuorumProgress {
    let voters = principals(voters);
    let rules = [(RULE, rule)];
    let merge = request(&voters)
        .source_facts(source)
        .authored_by(authors)
        .quorum(&rules);
    BranchAuthorization::all_from(RebacPolicy::new())
        .quorum_progress(target, &merge)
        .expect("a well-formed merge request")
}

#[test]
fn one_dual_holder_counts_twice_only_under_ordinary_all() {
    let mut w = world();
    w.allow(principal(2), &[Ability::Protect], GrantTarget::Branch(MAIN));
    let all = QuorumExpr::All(&[APPROVER, PROTECTOR]);
    const DISTINCT: QuorumExpr = QuorumExpr::AllDistinct(&[
        ApprovalClause::ability(ONE, Ability::Approve, false),
        ApprovalClause::ability(ONE, Ability::Protect, false),
    ]);
    let met = |rule, voters: &[u64]| progress_on(&w, &w, rule, voters, &nobody()).met;
    assert!(met(all, &[2]));
    assert!(!met(DISTINCT, &[2]));
    // 2 must leave the first slot for 3, who cannot fill the second.
    assert!(met(DISTINCT, &[2, 3]));
    assert!(met(DISTINCT, &[3, 2]));
}

#[test]
fn enough_voters_and_individual_counts_do_not_imply_a_matching() {
    const RULES: QuorumExpr = QuorumExpr::AllDistinct(&[
        ApprovalClause::group(NonZeroU8::new(2).unwrap(), QA, false),
        ApprovalClause::group(ONE, LEAD, false),
        ApprovalClause::ability(ONE, Ability::Protect, false),
    ]);
    let mut w = world();
    w.join(principal(2), QA)
        .join(principal(3), QA)
        .join(principal(2), LEAD);
    w.allow(principal(4), &[Ability::Protect], GrantTarget::Branch(MAIN));
    let test = |w: &FactWorld| progress_on(w, w, RULES, &[2, 3, 4, 6], &nobody());
    let short = test(&w);
    assert_eq!(slots(&short.counted), [2, 3, 4, 6]);
    assert!(!short.met);
    w.join(principal(4), QA);
    assert!(test(&w).met);
}

#[test]
fn group_members_still_need_approval_standing_row_access_and_separation() {
    use ApprovalDiscard::*;
    let rule = QuorumExpr::Group {
        count: ONE,
        group: QA,
        distinct_from_authors: true,
    };
    let mut w = world();
    w.join(principal(2), LEAD).join(LEAD, QA);
    for member in [1, 3, 6, 7] {
        w.join(principal(member), QA);
    }
    let check = |w: &FactWorld, source: &FactWorld, who, authors: &AuthorSet| {
        progress_on(w, source, rule, &[who], authors)
    };
    assert!(check(&w, &w, 2, &nobody()).met);
    for (who, why) in [
        (1, Lander),
        (4, LacksAbility),
        (6, LacksAbility),
        (7, OutOfReach),
    ] {
        assert_eq!(
            check(&w, &w, who, &nobody()).discarded,
            [(principal(who), why)]
        );
    }
    let bob = principal(2);
    assert_eq!(
        check(&w, &w, 2, &AuthorSet::known([bob])).discarded,
        [(bob, AuthorCannotApprove)]
    );
    assert_eq!(
        check(&w, &w, 2, &AuthorSet::Unknown).discarded,
        [(bob, AuthorsUnknown)]
    );
    let mut source = w.clone();
    source.deny(bob, &[Ability::Read], GrantTarget::Scope(row(1, 0).scope()));
    assert_eq!(
        check(&w, &source, 2, &nobody()).discarded,
        [(bob, OutOfReach)]
    );
    w.memberships.remove(&(LEAD, QA));
    assert_eq!(check(&w, &w, 2, &nobody()).discarded, [(bob, LacksAbility)]);
    w.suspended.insert(principal(3));
    assert_eq!(
        check(&w, &w, 3, &nobody()).discarded,
        [(principal(3), Inactive)]
    );
}

const ALLOCATION: &str = include_str!("../../../../../proofs/lean/authz/QuorumAllocation.lean");

/// The proved answers of `QuorumAllocation.allocationCells`, in order.
fn allocation_vector() -> Vec<u64> {
    let start = ALLOCATION
        .find("def allocationVector ")
        .expect("Lean defines allocationVector");
    let list = &ALLOCATION[start..];
    let list = &list[list.find('[').expect("a list") + 1..list.find(']').expect("a closed list")];
    list.split(',')
        .map(|n| n.trim().parse().expect("a number"))
        .collect()
}

/// Groups 0, 1 and 2 of the Lean cells, one per clause.
const fn clause_group(clause: u64) -> EntityId {
    EntityId::new(worth_id::TableId::new(100), 20 + clause, 0)
}

/// Principals 2, 3 and 4 are the Lean approvers 0, 1 and 2. Bit
/// `3 * clause + approver` of `cell` puts the approver in the clause's group.
fn decided(rule: QuorumExpr, cell: u64, clauses: u64) -> u64 {
    let mut w = world();
    for clause in 0..clauses {
        for approver in 0..3 {
            if cell >> (3 * clause + approver) & 1 == 1 {
                w.join(principal(2 + approver), clause_group(clause));
            }
        }
    }
    u64::from(progress_on(&w, &w, rule, &[2, 3, 4], &nobody()).met)
}

#[test]
fn distinct_signers_are_allocated_as_the_lean_search_proves() {
    const SINGLES: QuorumExpr = QuorumExpr::AllDistinct(&[
        ApprovalClause::group(ONE, clause_group(0), false),
        ApprovalClause::group(ONE, clause_group(1), false),
        ApprovalClause::group(ONE, clause_group(2), false),
    ]);
    const PAIR: QuorumExpr = QuorumExpr::AllDistinct(&[
        ApprovalClause::group(NonZeroU8::new(2).unwrap(), clause_group(0), false),
        ApprovalClause::group(ONE, clause_group(1), false),
    ]);
    let singles = (0..512).map(|cell| decided(SINGLES, cell, 3));
    let pairs = (0..64).map(|cell| decided(PAIR, cell, 2));
    let production: Vec<u64> = singles.chain(pairs).collect();
    assert_eq!(production, allocation_vector());
}
