//! Approval quorums: a rule's clauses count only approvals from active
//! principals other than the merging one who read every touched row and
//! hold the clause's ability on the target; a clause separating approvers
//! from authors refuses every author and refuses outright when authors are
//! unknown. Only counted approvers are answered.

use std::num::NonZeroU8;

use worth_authz::{
    Ability, Audience, AuthorSet, BranchAuthorization, Error, GrantTarget, MergeRequest,
    QuorumExpr, RebacPolicy, RowRef, RuleId,
};
use worth_id::{BranchId, EntityId};

use super::world::{at, principal, row, FactWorld, MAIN};

const FEATURE: BranchId = BranchId::new(1);
const RULE: RuleId = RuleId::new(5);
const TWO_DISTINCT: QuorumExpr = at_least(2, Ability::Approve, true);
const PROTECTOR: QuorumExpr = at_least(1, Ability::Protect, false);
const APPROVER: QuorumExpr = at_least(1, Ability::Approve, false);

const fn at_least(count: u8, ability: Ability, distinct_from_authors: bool) -> QuorumExpr {
    let count = match NonZeroU8::new(count) {
        Some(count) => count,
        None => panic!("a quorum counts at least one"),
    };
    QuorumExpr::AtLeast {
        count,
        ability,
        distinct_from_authors,
    }
}

/// Alice (1) merges and approves; 2, 3 and 4 approve; 6 protects; 7
/// approves but reads nothing. Every approver but 7 reads scope 1.
fn world() -> FactWorld {
    let mut world = FactWorld::new();
    let scope = GrantTarget::Scope(row(1, 0).scope());
    let alice = principal(1);
    world.allow(
        alice,
        &[Ability::Merge, Ability::Approve],
        GrantTarget::Branch(MAIN),
    );
    world.allow(alice, &[Ability::Enter], GrantTarget::Branch(FEATURE));
    for slot in [1, 2, 3, 4, 6] {
        world.allow(principal(slot), &[Ability::Read], scope);
    }
    for slot in [2, 3, 4, 7] {
        world.allow(
            principal(slot),
            &[Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
    }
    world.allow(principal(6), &[Ability::Protect], GrantTarget::Branch(MAIN));
    world
}

fn principals(slots: &[u64]) -> Vec<EntityId> {
    slots.iter().map(|slot| principal(*slot)).collect()
}

/// The approvers counted toward `quorum` for Alice's merge of `FEATURE`
/// approved by `approvers`, authored by `authors`.
fn progress(quorum: QuorumExpr, approvers: &[u64], authors: &AuthorSet) -> Result<Vec<u64>, Error> {
    let (world, touched): (_, [RowRef; 1]) = (world(), [row(1, 1)]);
    let approvers = principals(approvers);
    let demanded = [(RULE, quorum)];
    let request = MergeRequest::new(Audience::new(principal(1), MAIN, at(0)), FEATURE, &touched)
        .approved_by_all(&approvers)
        .authored_by(authors)
        .quorum(&demanded);
    let counted =
        BranchAuthorization::all_from(RebacPolicy::new()).quorum_progress(&world, &request)?;
    Ok(counted.iter().map(|who| who.slot()).collect())
}

fn unmet() -> Result<Vec<u64>, Error> {
    Err(Error::QuorumUnmet {
        branch: MAIN,
        rule: RULE,
    })
}

fn nobody() -> AuthorSet {
    AuthorSet::known([])
}

#[test]
fn at_least_counts_distinct_holders_and_answers_only_them() {
    assert_eq!(progress(TWO_DISTINCT, &[2], &nobody()), unmet());
    assert_eq!(progress(TWO_DISTINCT, &[2, 3], &nobody()), Ok(vec![2, 3]));
    let bob_wrote = AuthorSet::known([principal(2)]);
    assert_eq!(progress(TWO_DISTINCT, &[2, 3], &bob_wrote), unmet());
    assert_eq!(
        progress(TWO_DISTINCT, &[2, 3, 4], &bob_wrote),
        Ok(vec![3, 4])
    );
}

#[test]
fn the_merging_principal_and_an_approver_who_cannot_read_never_count() {
    assert_eq!(progress(TWO_DISTINCT, &[1, 2], &nobody()), unmet());
    assert_eq!(progress(TWO_DISTINCT, &[7, 2], &nobody()), unmet());
    assert_eq!(
        progress(TWO_DISTINCT, &[7, 2, 3], &nobody()),
        Ok(vec![2, 3])
    );
}

#[test]
fn an_approver_holding_no_clause_ability_is_never_answered() {
    // 6 reads and is active but holds no approve.
    assert_eq!(
        progress(TWO_DISTINCT, &[6, 2, 3], &nobody()),
        Ok(vec![2, 3])
    );
}

#[test]
fn unknown_authors_refuse_a_separating_clause_but_not_another() {
    let refused = progress(TWO_DISTINCT, &[2, 3], &AuthorSet::Unknown);
    assert_eq!(refused, Err(Error::AuthorsUnknown { branch: MAIN }));
    assert_eq!(progress(APPROVER, &[2], &AuthorSet::Unknown), Ok(vec![2]));
}

#[test]
fn an_approver_named_twice_is_refused() {
    let refused = progress(APPROVER, &[2, 2], &nobody());
    assert_eq!(
        refused,
        Err(Error::ApproverRepeated {
            approver: principal(2)
        })
    );
}

#[test]
fn all_needs_every_clause_and_any_needs_one() {
    static BOTH: [QuorumExpr; 2] = [APPROVER, PROTECTOR];
    let all = QuorumExpr::All(&BOTH);
    assert_eq!(progress(all, &[2], &nobody()), unmet());
    assert_eq!(progress(all, &[2, 6], &nobody()), Ok(vec![2, 6]));
    let any = QuorumExpr::Any(&BOTH);
    assert_eq!(progress(any, &[6], &nobody()), Ok(vec![6]));
    assert_eq!(progress(any, &[7], &nobody()), unmet());
    assert_eq!(progress(QuorumExpr::Any(&[]), &[2, 6], &nobody()), unmet());
}

#[test]
fn recording_an_approval_needs_approve_on_the_branch_and_read_on_every_row() {
    let world = world();
    let authorization = BranchAuthorization::all_from(RebacPolicy::new());
    let touched = [row(1, 1)];
    let approve = |slot: u64| {
        let approver = Audience::new(principal(slot), MAIN, at(0));
        authorization.authorize_approval(&world, approver, &touched)
    };
    assert_eq!(approve(2), Ok(()));
    assert!(
        matches!(approve(7), Err(Error::RowsOutOfReach { .. })),
        "7 reads nothing"
    );
    assert!(
        matches!(
            approve(6),
            Err(Error::MissingRight {
                ability: Ability::Approve,
                ..
            })
        ),
        "6 holds no approve"
    );
}
