//! Approval quorums: a rule's clauses count only approvals from active
//! principals other than the merging one who read every touched row and
//! hold the clause's ability on the target; a clause separating approvers
//! from authors refuses every author and is unmet when authors are
//! unknown. Approvers must also take the touched rows out of the source as
//! a merge does (enter it, read them on its facts). Only approvers a
//! demanded quorum counts are answered.

mod allocation;

use std::num::NonZeroU8;

use worth_authz::{
    Ability, ApprovalDiscard, Audience, AuthorSet, BranchAuthorization, Error, GrantTarget,
    MergeAdmission, MergeRequest, QuorumExpr, QuorumProgress, RebacPolicy, RowRef, RuleId,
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
/// approves but reads nothing. Every approver but 7 reads scope 1, and
/// every principal enters the source.
fn world() -> FactWorld {
    let mut world = FactWorld::new();
    let scope = GrantTarget::Scope(row(1, 0).scope());
    let alice = principal(1);
    world.allow(
        alice,
        &[Ability::Merge, Ability::Approve],
        GrantTarget::Branch(MAIN),
    );
    world.allow(alice, &[Ability::Write], scope);
    for slot in [1, 2, 3, 4, 6, 7, 8] {
        world.allow(
            principal(slot),
            &[Ability::Enter],
            GrantTarget::Branch(FEATURE),
        );
    }
    for slot in [1, 2, 3, 4, 6, 8] {
        world.allow(principal(slot), &[Ability::Read], scope);
    }
    for slot in [2, 3, 4, 7] {
        world.allow(
            principal(slot),
            &[Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
    }
    world.allow(
        principal(8),
        &[Ability::Approve, Ability::Protect],
        GrantTarget::Branch(MAIN),
    );
    world.allow(principal(6), &[Ability::Protect], GrantTarget::Branch(MAIN));
    world
}

fn principals(slots: &[u64]) -> Vec<EntityId> {
    slots.iter().map(|slot| principal(*slot)).collect()
}

const TOUCHED: [RowRef; 1] = [row_ref()];

/// The one touched row: `row(1, 1)`.
const fn row_ref() -> RowRef {
    let entity = EntityId::new(worth_id::TableId::new(1), 1, 0);
    RowRef::new(entity, worth_id::ScopeKey::__from_raw_storage(1))
}

/// Whether `quorum` is met for Alice's merge of `FEATURE` approved by
/// `approvers`, authored by `authors`, judged on `source` as the source's
/// facts, and the approvers it counts.
fn judged(
    quorum: QuorumExpr,
    approvers: &[u64],
    authors: &AuthorSet,
    source: &FactWorld,
) -> Result<(bool, Vec<u64>), Error> {
    let progress = judge(quorum, approvers, authors, source)?;
    Ok((progress.met, slots(&progress.counted)))
}

fn judge(
    quorum: QuorumExpr,
    approvers: &[u64],
    authors: &AuthorSet,
    source: &FactWorld,
) -> Result<QuorumProgress, Error> {
    let world = world();
    let approvers = principals(approvers);
    let demanded = [(RULE, quorum)];
    let request = MergeRequest::new(Audience::new(principal(1), MAIN, at(0)), FEATURE, &TOUCHED)
        .source_facts(source)
        .approved_by_all(&approvers)
        .authored_by(authors)
        .quorum(&demanded);
    BranchAuthorization::all_from(RebacPolicy::new()).quorum_progress(&world, &request)
}

fn slots(principals: &[EntityId]) -> Vec<u64> {
    principals.iter().map(|who| who.slot()).collect()
}

/// Every approver `quorum` does not count, with why.
fn discarded(
    quorum: QuorumExpr,
    approvers: &[u64],
    authors: &AuthorSet,
) -> Vec<(u64, ApprovalDiscard)> {
    let progress = judge(quorum, approvers, authors, &world()).expect("a quorum is judged");
    let discarded = progress.discarded.iter();
    discarded.map(|(who, why)| (who.slot(), *why)).collect()
}

fn progress(
    quorum: QuorumExpr,
    approvers: &[u64],
    authors: &AuthorSet,
) -> Result<(bool, Vec<u64>), Error> {
    judged(quorum, approvers, authors, &world())
}

fn met(slots: &[u64]) -> Result<(bool, Vec<u64>), Error> {
    Ok((true, slots.to_vec()))
}

fn unmet(slots: &[u64]) -> Result<(bool, Vec<u64>), Error> {
    Ok((false, slots.to_vec()))
}

fn nobody() -> AuthorSet {
    AuthorSet::known([])
}

#[test]
fn at_least_counts_distinct_holders_and_answers_only_them() {
    assert_eq!(progress(TWO_DISTINCT, &[2], &nobody()), unmet(&[2]));
    assert_eq!(progress(TWO_DISTINCT, &[2, 3], &nobody()), met(&[2, 3]));
    let bob_wrote = AuthorSet::known([principal(2)]);
    assert_eq!(progress(TWO_DISTINCT, &[2, 3], &bob_wrote), unmet(&[3]));
    assert_eq!(progress(TWO_DISTINCT, &[2, 3, 4], &bob_wrote), met(&[3, 4]));
}

#[test]
fn the_merging_principal_and_an_approver_who_cannot_read_never_count() {
    assert_eq!(progress(TWO_DISTINCT, &[1, 2], &nobody()), unmet(&[2]));
    assert_eq!(progress(TWO_DISTINCT, &[7, 2], &nobody()), unmet(&[2]));
    assert_eq!(progress(TWO_DISTINCT, &[7, 2, 3], &nobody()), met(&[2, 3]));
}

#[test]
fn an_approver_holding_no_clause_ability_is_never_answered() {
    // 6 reads and still protects but has no active approval grant.
    assert_eq!(progress(PROTECTOR, &[6], &nobody()), unmet(&[]));
    assert_eq!(progress(TWO_DISTINCT, &[6, 2, 3], &nobody()), met(&[2, 3]));
}

#[test]
fn unknown_authors_leave_a_separating_clause_unmet_but_not_another() {
    assert_eq!(
        progress(TWO_DISTINCT, &[2, 3], &AuthorSet::Unknown),
        unmet(&[])
    );
    assert_eq!(progress(APPROVER, &[2], &AuthorSet::Unknown), met(&[2]));
}

#[test]
fn every_approver_left_uncounted_is_named_with_its_reason() {
    use ApprovalDiscard::{AuthorCannotApprove, AuthorsUnknown, LacksAbility, Lander, OutOfReach};
    let bob_wrote = AuthorSet::known([principal(2)]);
    let all = [1, 2, 3, 6, 7];
    assert_eq!(
        discarded(TWO_DISTINCT, &all, &bob_wrote),
        [
            (1, Lander),
            (7, OutOfReach),
            (2, AuthorCannotApprove),
            (6, LacksAbility)
        ]
    );
    assert_eq!(
        discarded(TWO_DISTINCT, &[2, 3], &AuthorSet::Unknown),
        [(2, AuthorsUnknown), (3, AuthorsUnknown)]
    );
    assert_eq!(discarded(APPROVER, &[2, 3], &bob_wrote), []);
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
    assert_eq!(progress(all, &[2], &nobody()), unmet(&[2]));
    assert_eq!(progress(all, &[2, 8], &nobody()), met(&[2, 8]));
    let any = QuorumExpr::Any(&BOTH);
    assert_eq!(progress(any, &[8], &nobody()), met(&[8]));
    assert_eq!(progress(any, &[7], &nobody()), unmet(&[]));
    assert_eq!(
        progress(QuorumExpr::Any(&[]), &[2, 8], &nobody()),
        unmet(&[])
    );
}

#[test]
fn unknown_authors_leave_every_other_clause_of_a_composite_to_decide() {
    use ApprovalDiscard::AuthorsUnknown;
    static BOTH: [QuorumExpr; 2] = [TWO_DISTINCT, PROTECTOR];
    let unknown = AuthorSet::Unknown;
    // 8 holds the protector clause; the separating clause before it
    // neither holds nor fails, so it decides nothing for 8.
    let any = QuorumExpr::Any(&BOTH);
    assert_eq!(progress(any, &[2, 3, 8], &unknown), met(&[8]));
    let all = QuorumExpr::All(&BOTH);
    assert_eq!(progress(all, &[2, 3, 8], &unknown), unmet(&[8]));
    let left_out = [(2, AuthorsUnknown), (3, AuthorsUnknown)];
    assert_eq!(discarded(all, &[2, 3, 8], &unknown), left_out);
}

#[test]
fn an_approver_the_source_withholds_never_counts() {
    // Bob reads the row on the target, but the source denies him read.
    let mut denying = world();
    let scope = GrantTarget::Scope(row(1, 0).scope());
    denying.deny(principal(2), &[Ability::Read], scope);
    assert_eq!(
        judged(TWO_DISTINCT, &[2, 3, 4], &nobody(), &denying),
        met(&[3, 4])
    );
    assert_eq!(
        judged(TWO_DISTINCT, &[2, 3], &nobody(), &denying),
        unmet(&[3])
    );
    // Nor does one who may no longer enter the source.
    let mut barred = world();
    barred.deny(
        principal(3),
        &[Ability::Enter],
        GrantTarget::Branch(FEATURE),
    );
    assert_eq!(
        judged(TWO_DISTINCT, &[2, 3, 4], &nobody(), &barred),
        met(&[2, 4])
    );
}

/// The merge gate admitting Alice's merge of `FEATURE` touching `TOUCHED`.
fn gate(request: &MergeRequest<'_>, world: &FactWorld) -> Result<MergeAdmission, Error> {
    BranchAuthorization::all_from(RebacPolicy::new())
        .merge_gate()
        .admit(world, request)
}

fn request(approvers: &[EntityId]) -> MergeRequest<'_> {
    MergeRequest::new(Audience::new(principal(1), MAIN, at(0)), FEATURE, &TOUCHED)
        .approved_by_all(approvers)
}

#[test]
fn the_merge_gate_refuses_an_unmet_quorum_and_unknown_authors() {
    let (world, approvers) = (world(), principals(&[2]));
    let demanded = [(RULE, TWO_DISTINCT)];
    let unmet = gate(
        &request(&approvers).authored_by(&nobody()).quorum(&demanded),
        &world,
    );
    assert_eq!(
        unmet.err(),
        Some(Error::QuorumUnmet {
            branch: MAIN,
            rule: RULE
        })
    );
    let unknown = AuthorSet::Unknown;
    let refused = gate(
        &request(&approvers).authored_by(&unknown).quorum(&demanded),
        &world,
    );
    assert_eq!(refused.err(), Some(Error::AuthorsUnknown { branch: MAIN }));
}

#[test]
fn a_merge_demanding_no_quorum_answers_no_approver() {
    // Bob authored the merge and Carol holds no approve any more: with
    // no rule demanding a quorum, neither is answered (nor anyone else).
    let (world, approvers) = (world(), principals(&[2, 3, 6]));
    let bob_wrote = AuthorSet::known([principal(2)]);
    let admitted = gate(&request(&approvers).authored_by(&bob_wrote), &world).expect("admitted");
    assert_eq!(admitted.approvers(), &[] as &[EntityId]);
}

#[test]
fn a_named_approver_must_read_every_touched_row_at_both_branches() {
    let world = world();
    // 7 approves but reads nothing.
    let refused = gate(&request(&[]).approved_by(principal(7)), &world);
    assert!(
        matches!(refused, Err(Error::RowsOutOfReach { .. })),
        "{refused:?}"
    );
    let mut denying = world.clone();
    denying.deny(
        principal(2),
        &[Ability::Read],
        GrantTarget::Scope(row(1, 0).scope()),
    );
    let refused = gate(
        &request(&[])
            .approved_by(principal(2))
            .source_facts(&denying),
        &world,
    );
    assert!(
        matches!(refused, Err(Error::RowsOutOfReach { .. })),
        "{refused:?}"
    );
    let admitted = gate(&request(&[]).approved_by(principal(2)), &world).expect("admitted");
    assert_eq!(admitted.approver(), Some(principal(2)));
}

#[test]
fn recording_an_approval_needs_approve_and_read_on_both_branches() {
    let mut barred = world();
    barred.deny(
        principal(2),
        &[Ability::Enter],
        GrantTarget::Branch(FEATURE),
    );
    let world = world();
    let authorization = BranchAuthorization::all_from(RebacPolicy::new());
    let approve = |slot: u64, source: &FactWorld| {
        let approver = Audience::new(principal(slot), MAIN, at(0));
        authorization.authorize_approval(&world, approver, (FEATURE, source), &TOUCHED)
    };
    assert_eq!(approve(2, &world), Ok(()));
    assert!(
        matches!(approve(7, &world), Err(Error::RowsOutOfReach { .. })),
        "7 reads nothing"
    );
    assert!(
        matches!(
            approve(6, &world),
            Err(Error::MissingRight {
                ability: Ability::Approve,
                ..
            })
        ),
        "6 holds no approve"
    );
    assert!(
        matches!(
            approve(2, &barred),
            Err(Error::MissingRight {
                ability: Ability::Enter,
                ..
            })
        ),
        "2 may not enter the source"
    );
}
