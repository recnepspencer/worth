//! A fresh-authentication proof is issued only for a credential the
//! authenticator verifies, under the nonce it names; it satisfies only the
//! challenge it is bound to, while it is young enough, and once under a
//! single-use policy; and a step-up decision never tells an audience without
//! baseline rights why a proof would have failed.

use std::cell::RefCell;
use std::collections::BTreeSet;

use worth_authz::{
    Ability, Access, Audience, AuthChallenge, AuthChallengePolicy, Authorizer, Decision,
    DenialReason, Error, FreshAuthDecision, FreshAuthProof, FreshAuthRefusal, FreshAuthenticator,
    GrantTarget, IntentDigest, RebacPolicy,
};
use worth_id::EntityId;
use worth_value::Timestamp;

use super::world::{at, principal, rights, row, FactWorld, MAIN};

const SIGN: IntentDigest = IntentDigest::new([1; 32]);
const REVEAL: IntentDigest = IntentDigest::new([2; 32]);

fn subject() -> GrantTarget {
    GrantTarget::Entity(row(1, 1).entity())
}

/// One-time codes: a code names the principal it was sent to and the
/// event's nonce, and authenticates only that principal.
struct OneTimeCodes;

impl FreshAuthenticator for OneTimeCodes {
    type Credential = (EntityId, u64);

    fn authenticate(
        &self,
        who: EntityId,
        &(sent_to, nonce): &(EntityId, u64),
        _: Timestamp,
    ) -> Option<u64> {
        (sent_to == who).then_some(nonce)
    }
}

fn issue(
    who: u64,
    intent: IntentDigest,
    coverage: GrantTarget,
    issued: i64,
    nonce: u64,
) -> FreshAuthProof {
    let code = (principal(who), nonce);
    FreshAuthProof::issue(
        &OneTimeCodes,
        &code,
        principal(who),
        intent,
        [coverage],
        at(issued),
    )
    .expect("the code authenticates its principal")
}

fn proof(who: u64, intent: IntentDigest, coverage: GrantTarget, issued: i64) -> FreshAuthProof {
    issue(who, intent, coverage, issued, 77)
}

fn admit(
    policy: AuthChallengePolicy,
    proof: &FreshAuthProof,
    now: i64,
) -> Result<Option<u64>, FreshAuthRefusal> {
    let challenge = AuthChallenge::new(principal(1), SIGN, subject());
    match policy.admit(proof, &challenge, at(now), |nonce| nonce == 5) {
        Ok(admission) => Ok(admission.spends()),
        Err(Error::FreshAuthRefused { refusal }) => Err(refusal),
        Err(other) => panic!("unexpected {other}"),
    }
}

#[test]
fn a_proof_is_issued_only_for_an_authenticated_credential_under_its_nonce() {
    let someone_elses = (principal(2), 9);
    assert_eq!(
        FreshAuthProof::issue(
            &OneTimeCodes,
            &someone_elses,
            principal(1),
            SIGN,
            [subject()],
            at(0)
        ),
        Err(Error::FreshAuthRefused {
            refusal: FreshAuthRefusal::NotAuthenticated
        })
    );
    let issued = issue(1, SIGN, subject(), 3, 9);
    assert_eq!(
        (issued.principal(), issued.nonce(), issued.issued_at()),
        (principal(1), 9, at(3))
    );
    assert_eq!(issued.coverage().collect::<Vec<_>>(), [subject()]);
}

#[test]
fn a_proof_satisfies_only_its_principal_intent_subject_and_age() {
    let policy = AuthChallengePolicy::new(1_000);
    let other_subject = GrantTarget::Entity(row(1, 2).entity());
    for (presented, now, expected) in [
        (proof(1, SIGN, subject(), 0), 1_000, Ok(None)),
        (
            proof(1, SIGN, subject(), 0),
            1_001,
            Err(FreshAuthRefusal::Stale),
        ),
        (
            proof(1, SIGN, subject(), 10),
            9,
            Err(FreshAuthRefusal::IssuedInFuture),
        ),
        (
            proof(2, SIGN, subject(), 0),
            10,
            Err(FreshAuthRefusal::WrongPrincipal),
        ),
        (
            proof(1, REVEAL, subject(), 0),
            10,
            Err(FreshAuthRefusal::WrongIntent),
        ),
        (
            proof(1, SIGN, other_subject, 0),
            10,
            Err(FreshAuthRefusal::SubjectNotCovered),
        ),
    ] {
        assert_eq!(
            admit(policy, &presented, now),
            expected,
            "{presented:?} at {now}"
        );
    }
}

#[test]
fn a_single_use_proof_names_its_nonce_and_is_refused_once_spent() {
    let policy = AuthChallengePolicy::new(1_000).single_use();
    assert_eq!(
        admit(policy, &proof(1, SIGN, subject(), 0), 5),
        Ok(Some(77))
    );
    let spent = issue(1, SIGN, subject(), 0, 5);
    assert_eq!(
        admit(policy, &spent, 5),
        Err(FreshAuthRefusal::AlreadySpent)
    );
    assert_eq!(
        admit(AuthChallengePolicy::new(1_000), &spent, 5),
        Ok(None),
        "reusable policy"
    );
}

fn decide(
    policy: AuthChallengePolicy,
    access: &Access<'_>,
    presented: Option<&FreshAuthProof>,
    spent: impl Fn(u64) -> bool,
) -> FreshAuthDecision {
    policy
        .decide(
            access,
            row(1, 1),
            rights(&[Ability::Reveal]),
            SIGN,
            presented,
            spent,
        )
        .expect("decision")
}

/// The decision under a reusable policy, whose admissions retire nothing.
fn step_up(access: &Access<'_>, presented: Option<&FreshAuthProof>) -> Decision {
    match decide(AuthChallengePolicy::new(1_000), access, presented, |_| {
        false
    }) {
        FreshAuthDecision::Allowed(admission) => {
            assert_eq!(admission.spends(), None, "a reusable policy spends nothing");
            Decision::Allowed
        }
        FreshAuthDecision::Denied(reason) => Decision::Denied(reason),
    }
}

#[test]
fn a_single_use_step_up_hands_back_its_nonce_and_refuses_a_replay_once_retired() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Reveal],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(500)))
        .expect("access");
    let single_use = AuthChallengePolicy::new(1_000).single_use();
    let presented = proof(1, SIGN, subject(), 0);
    let retired = RefCell::new(BTreeSet::new());
    let spent = |nonce| retired.borrow().contains(&nonce);
    let FreshAuthDecision::Allowed(admission) =
        decide(single_use, &access, Some(&presented), spent)
    else {
        panic!("a fresh, covering proof is allowed");
    };
    assert_eq!(admission.spends(), Some(presented.nonce()));
    assert!(
        matches!(
            decide(single_use, &access, Some(&presented), spent),
            FreshAuthDecision::Allowed(_)
        ),
        "until its nonce is retired the proof stays admissible"
    );
    retired.borrow_mut().extend(admission.spends());
    assert_eq!(
        decide(single_use, &access, Some(&presented), spent),
        FreshAuthDecision::Denied(DenialReason::FreshAuthRequired),
        "a replay after retirement is refused"
    );
}

#[test]
fn a_step_up_reports_coverage_and_freshness_only_to_an_entitled_audience() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Reveal],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    let policy = RebacPolicy::new();
    let authorizer = Authorizer::new(&world, &policy);
    let entitled = authorizer
        .access(Audience::new(principal(1), MAIN, at(500)))
        .expect("access");
    let outsider = authorizer
        .access(Audience::new(principal(2), MAIN, at(500)))
        .expect("access");
    let elsewhere = GrantTarget::Entity(row(1, 2).entity());
    let by_scope = GrantTarget::Scope(row(1, 1).scope());
    let denied = |reason| Decision::Denied(reason);
    assert_eq!(
        step_up(&entitled, Some(&proof(1, SIGN, subject(), 0))),
        Decision::Allowed
    );
    assert_eq!(
        step_up(&entitled, Some(&proof(1, SIGN, by_scope, 0))),
        Decision::Allowed
    );
    assert_eq!(
        step_up(&entitled, None),
        denied(DenialReason::FreshAuthRequired)
    );
    assert_eq!(
        step_up(&entitled, Some(&proof(1, SIGN, elsewhere, 0))),
        denied(DenialReason::ScopeMismatch)
    );
    assert_eq!(
        step_up(&entitled, Some(&proof(1, REVEAL, subject(), 0))),
        denied(DenialReason::FreshAuthRequired)
    );
    assert_eq!(
        step_up(&entitled, Some(&proof(1, SIGN, subject(), -501))),
        denied(DenialReason::FreshAuthRequired)
    );
    for presented in [
        None,
        Some(proof(2, SIGN, elsewhere, 0)),
        Some(proof(2, SIGN, subject(), 0)),
    ] {
        assert_eq!(
            step_up(&outsider, presented.as_ref()),
            denied(DenialReason::NotGranted)
        );
    }
}
