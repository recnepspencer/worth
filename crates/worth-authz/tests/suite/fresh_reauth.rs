//! A fresh-authentication proof satisfies only the challenge it is bound
//! to, while it is young enough, and once under a single-use policy; and a
//! step-up decision never tells an audience without baseline rights why a
//! proof would have failed.

use worth_authz::{
    Ability, Access, Audience, AuthChallenge, AuthChallengePolicy, Authorizer, Decision,
    DenialReason, Error, FreshAuthProof, FreshAuthRefusal, GrantTarget, IntentDigest, RebacPolicy,
};

use super::world::{at, principal, rights, row, FactWorld, MAIN};

const SIGN: IntentDigest = IntentDigest::new([1; 32]);
const REVEAL: IntentDigest = IntentDigest::new([2; 32]);

fn subject() -> GrantTarget {
    GrantTarget::Entity(row(1, 1).entity())
}

fn proof(who: u64, intent: IntentDigest, coverage: GrantTarget, issued: i64) -> FreshAuthProof {
    FreshAuthProof::issue(principal(who), intent, [coverage], at(issued), 77)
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
    let spent = FreshAuthProof::issue(principal(1), SIGN, [subject()], at(0), 5);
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

fn step_up(access: &Access<'_>, presented: Option<&FreshAuthProof>) -> Decision {
    AuthChallengePolicy::new(1_000)
        .decide(
            access,
            row(1, 1),
            rights(&[Ability::Reveal]),
            SIGN,
            presented,
            |_| false,
        )
        .expect("decision")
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
