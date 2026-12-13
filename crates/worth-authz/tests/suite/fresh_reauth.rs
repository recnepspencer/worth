//! A fresh-authentication proof is issued only for a request the
//! authenticator verifies, under the nonce and instant it observed; it is
//! admitted only from the issuer a policy trusts; it satisfies only the
//! challenge it is bound to, while it is young enough, and once under a
//! single-use policy; and a step-up decision never tells an audience without
//! baseline rights why a proof would have failed.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::OnceLock;

use worth_authz::{
    Ability, Access, Audience, AuthChallenge, AuthChallengePolicy, AuthenticatedEvent, Authorizer,
    Decision, DenialReason, Error, FreshAuthDecision, FreshAuthIssuer, FreshAuthProof,
    FreshAuthRefusal, FreshAuthRequest, FreshAuthenticator, GrantTarget, IntentDigest, RebacPolicy,
};
use worth_id::EntityId;

use super::world::{at, principal, rights, row, FactWorld, MAIN};

const SIGN: IntentDigest = IntentDigest::new([1; 32]);
const REVEAL: IntentDigest = IntentDigest::new([2; 32]);

fn subject() -> GrantTarget {
    GrantTarget::Entity(row(1, 1).entity())
}

/// A one-time code: sent to one principal for one intent over one subject;
/// the authenticator observed it used at `used_at` as event `nonce`.
struct Code {
    sent_to: EntityId,
    intent: IntentDigest,
    covers: GrantTarget,
    used_at: i64,
    nonce: u64,
}

/// Verifies a code for exactly the request it was sent for.
struct OneTimeCodes;

impl FreshAuthenticator for OneTimeCodes {
    type Credential = Code;

    fn authenticate(
        &self,
        request: FreshAuthRequest<'_>,
        code: &Code,
    ) -> Option<AuthenticatedEvent> {
        let sent_for = (code.sent_to, code.intent, [code.covers]);
        (sent_for == (request.principal, request.intent, [request.coverage[0]])
            && request.coverage.len() == 1)
            .then(|| AuthenticatedEvent::new(code.nonce, at(code.used_at)))
    }
}

/// The installation's issuer, which every policy here trusts.
fn codes() -> &'static FreshAuthIssuer<OneTimeCodes> {
    static ISSUER: OnceLock<FreshAuthIssuer<OneTimeCodes>> = OnceLock::new();
    ISSUER.get_or_init(|| FreshAuthIssuer::new(OneTimeCodes))
}

fn trusted(max_age_micros: u64) -> AuthChallengePolicy {
    AuthChallengePolicy::new(max_age_micros).trusting(codes())
}

fn code(who: u64, intent: IntentDigest, covers: GrantTarget, used_at: i64, nonce: u64) -> Code {
    let sent_to = principal(who);
    Code {
        sent_to,
        intent,
        covers,
        used_at,
        nonce,
    }
}

fn issue(
    who: u64,
    intent: IntentDigest,
    covers: GrantTarget,
    used_at: i64,
    nonce: u64,
) -> FreshAuthProof {
    let code = code(who, intent, covers, used_at, nonce);
    codes()
        .issue(&code, principal(who), intent, [covers])
        .expect("the code authenticates its request")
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
fn a_proof_is_issued_only_for_the_request_its_code_was_sent_for() {
    let sent = code(1, SIGN, subject(), 3, 9);
    let other_subject = GrantTarget::Entity(row(1, 2).entity());
    for (who, intent, covers) in [
        (principal(2), SIGN, vec![subject()]),
        (principal(1), REVEAL, vec![subject()]),
        (principal(1), SIGN, vec![other_subject]),
        (principal(1), SIGN, vec![subject(), other_subject]),
    ] {
        assert_eq!(
            codes().issue(&sent, who, intent, covers.clone()),
            Err(Error::FreshAuthRefused {
                refusal: FreshAuthRefusal::NotAuthenticated
            }),
            "{who:?} {intent:?} {covers:?}"
        );
    }
    let issued = codes()
        .issue(&sent, principal(1), SIGN, [subject(), subject()])
        .expect("authenticates");
    assert_eq!(
        (issued.principal(), issued.intent(), issued.nonce()),
        (principal(1), SIGN, 9)
    );
    assert_eq!(issued.issued_at(), at(3), "the authenticator's instant");
    assert_eq!(issued.coverage().collect::<Vec<_>>(), [subject()]);
    assert!(issued.issued_by(codes()));
}

#[test]
fn a_proof_from_any_issuer_but_the_trusted_one_is_refused() {
    let genuine = issue(1, SIGN, subject(), 0, 77);
    let rogue = FreshAuthIssuer::new(OneTimeCodes);
    let forged = rogue
        .issue(
            &code(1, SIGN, subject(), 0, 77),
            principal(1),
            SIGN,
            [subject()],
        )
        .expect("the rogue's own authenticator accepts");
    assert!(forged.issued_by(&rogue) && !forged.issued_by(codes()));
    let untrusted = Err(FreshAuthRefusal::UntrustedIssuer);
    assert_eq!(admit(trusted(1_000), &genuine, 0), Ok(None));
    assert_eq!(admit(trusted(1_000), &forged, 0), untrusted);
    assert_eq!(
        admit(AuthChallengePolicy::new(1_000), &genuine, 0),
        untrusted
    );
    assert_eq!(
        admit(
            AuthChallengePolicy::new(1_000).trusting(&rogue),
            &genuine,
            0
        ),
        untrusted
    );
}

#[test]
fn a_proof_satisfies_only_its_principal_intent_subject_and_age() {
    let policy = trusted(1_000);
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
    let policy = trusted(1_000).single_use();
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
        admit(trusted(1_000), &spent, 5),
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
    match decide(trusted(1_000), access, presented, |_| false) {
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
    let single_use = trusted(1_000).single_use();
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
    let forged = FreshAuthIssuer::new(OneTimeCodes)
        .issue(
            &code(1, SIGN, subject(), 0, 77),
            principal(1),
            SIGN,
            [subject()],
        )
        .expect("issued");
    assert_eq!(
        step_up(&entitled, Some(&forged)),
        denied(DenialReason::FreshAuthRequired),
        "a rogue issuer's proof, matching in every other way"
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

#[test]
fn every_admission_binds_the_challenge_and_first_invalid_microsecond() {
    let who = principal(1);
    let challenge = AuthChallenge::new(who, SIGN, subject());
    let presented = proof(1, SIGN, subject(), 5);
    for policy in [trusted(10), trusted(10).single_use()] {
        let allowed = policy
            .admit(&presented, &challenge, at(15), |_| false)
            .expect("the proof is within its inclusive age");
        assert_eq!(allowed.deadline(who, SIGN), Ok(Some(at(16))));
        assert!(allowed.deadline(principal(2), SIGN).is_err());
        assert!(allowed.deadline(who, REVEAL).is_err());
        assert_eq!(admit(policy, &presented, 16), Err(FreshAuthRefusal::Stale));
    }
    let allowed = trusted(u64::MAX)
        .admit(&presented, &challenge, at(i64::MAX), |_| false)
        .expect("the proof is within its inclusive age");
    assert_eq!(allowed.deadline(who, SIGN), Ok(None));
}
