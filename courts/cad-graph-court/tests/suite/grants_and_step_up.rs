//! Authority end to end on a parts graph: grants bounded in time against
//! the home's clock, down to a live subscription; delegation that a
//! revocation cascades through; a conflict of interest withholding a
//! write; separation of duty against the recorded author; optional fields
//! disclosed three ways; a single-use step-up spent atomically and blind
//! to whether its entity exists; and a write of a row's own value judged
//! like any other, so its success never confirms a guessed value.

use std::time::Duration;

use cad_graph_court::READER;
use worth_authz::{
    require_distinct_recorded_actor, Ability, AuthChallengePolicy, AuthenticatedEvent,
    DenialReason, DisclosedOptional, FreshAuthDecision, FreshAuthIssuer, FreshAuthProof,
    FreshAuthRefusal, FreshAuthRequest, FreshAuthenticator, Grant, GrantTarget, IntentDigest,
    Rights,
};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{Error, StepUp, MAIN};
use worth_value::{Timestamp, Value};

use super::part_graph::{
    blank, part, Parts, ADMIN, AUTHORED, HIDDEN, PART, PARTS_IN, PERSON, SEEN, SHAPE,
};

const BOB: EntityId = EntityId::new(TableId::new(90), 1, 0);
const CAROL: EntityId = EntityId::new(TableId::new(90), 2, 0);

/// The court's authenticator: a credential is the nonce and instant of the
/// event it proves. What step-up admits is under test here, not
/// authentication.
struct Passkeys;

impl FreshAuthenticator for Passkeys {
    type Credential = (u64, Timestamp);

    fn authenticate(
        &self,
        _: FreshAuthRequest<'_>,
        &(nonce, at): &(u64, Timestamp),
    ) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(nonce, at))
    }
}

fn step_up_proof(
    issuer: &FreshAuthIssuer<Passkeys>,
    who: EntityId,
    intent: IntentDigest,
    on: ScopeKey,
    event: (u64, Timestamp),
) -> FreshAuthProof {
    issuer
        .issue(&event, who, intent, [GrantTarget::Scope(on)])
        .expect("passkeys authenticate")
}

fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(89), slot, 0)
}

fn on_seen(id: u64, who: EntityId, abilities: &[Ability]) -> Grant {
    Grant::allow(
        grant_id(id),
        who,
        Rights::of(abilities),
        GrantTarget::Scope(SEEN),
    )
}

/// Activates the grants' subjects, commits the grants, and lets each
/// subject enter and commit to `MAIN`.
fn admit(parts: &Parts, grants: &[Grant]) {
    parts.act(|tx| {
        for grant in grants {
            tx.set_principal(grant.subject(), true)?;
            tx.grant(grant)?;
            tx.grant(&Grant::allow(
                grant_id(1 << 40 | grant.id().slot()),
                grant.subject(),
                Rights::of(&[Ability::Enter, Ability::Commit]),
                GrantTarget::Branch(MAIN),
            ))?;
        }
        Ok(())
    });
}

fn sees(parts: &Parts, who: EntityId, entity: EntityId) -> bool {
    parts
        .home
        .view(MAIN, who, None)
        .unwrap()
        .exists(entity)
        .unwrap()
}

fn at(micros: i64) -> Timestamp {
    Timestamp::from_unix_micros(micros)
}

#[test]
fn a_time_bounded_grant_admits_only_inside_its_window_and_cuts_off_a_live_reader() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    let now = parts.home.clock().unwrap().unix_micros();
    let window = on_seen(1, BOB, &[Ability::Read])
        .starting_at(at(now + 1_000_000))
        .expiring_at(at(now + 3_000_000));
    admit(&parts, &[window]);
    assert!(!sees(&parts, BOB, target), "not yet valid");
    parts.clock.advance(Duration::from_secs(1)).unwrap();
    assert!(sees(&parts, BOB, target));
    let live = parts.home.subscribe(MAIN, BOB).unwrap();
    let bump = |value: i64| parts.act(|tx| tx.put(target, SHAPE, vec![Value::Int(value)]));
    bump(2);
    assert_eq!(live.poll().unwrap().changes.len(), 1);
    parts.clock.advance(Duration::from_secs(2)).unwrap();
    assert!(!sees(&parts, BOB, target), "expired at the home's clock");
    bump(3);
    assert!(
        live.poll().unwrap().changes.is_empty(),
        "the live reader is cut off"
    );
}

#[test]
fn revoking_a_delegating_grant_cascades_to_every_grant_delegated_from_it() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    let parent = on_seen(1, ADMIN, &[Ability::Read]).delegable();
    let child = on_seen(2, BOB, &[Ability::Read]).delegated_from(grant_id(1));
    let undelegable = on_seen(3, ADMIN, &[Ability::Write]);
    let stray = on_seen(4, CAROL, &[Ability::Read]).delegated_from(grant_id(3));
    admit(&parts, &[parent, child, undelegable, stray]);
    assert!(sees(&parts, BOB, target));
    assert!(
        !sees(&parts, CAROL, target),
        "a non-delegable parent delegates nothing"
    );
    parts.act(|tx| tx.revoke(GrantTarget::Scope(SEEN), grant_id(1)));
    assert!(!sees(&parts, BOB, target), "the revocation cascades");
}

#[test]
fn an_author_may_not_write_its_part_nor_approve_its_own_work() {
    let parts = Parts::new(blank());
    let (author, own, other) = parts.act(|tx| {
        // People sit apart from the assembly, which holds only its own.
        let author = tx.create(PERSON, 7, SEEN)?;
        let (own, other) = (part(tx, SEEN)?, part(tx, SEEN)?);
        tx.relate(AUTHORED, own, author)?;
        Ok((author, own, other))
    });
    let writers = [Ability::Read, Ability::Write];
    admit(
        &parts,
        &[on_seen(1, author, &writers), on_seen(2, BOB, &writers)],
    );
    let write = |who: EntityId, part: EntityId| {
        let mut tx = parts.home.begin(MAIN, Some(who.into())).unwrap();
        tx.put(part, SHAPE, vec![Value::Int(5)])?;
        parts.home.commit(tx).into_result().map(|_| ())
    };
    assert!(matches!(write(author, own), Err(Error::Authz(_))));
    write(author, other).unwrap();
    write(BOB, own).unwrap();
    let recorded = parts.act(|tx| Ok((tx.targets(AUTHORED, own)?, tx.targets(AUTHORED, other)?)));
    assert!(require_distinct_recorded_actor(author, recorded.0.first().copied()).is_err());
    require_distinct_recorded_actor(BOB, recorded.0.first().copied()).unwrap();
    assert!(require_distinct_recorded_actor(BOB, recorded.1.first().copied()).is_err());
}

#[test]
fn an_optional_field_is_present_absent_or_withheld_by_what_the_reader_may_see() {
    let parts = Parts::new(blank());
    let (set, unset, hidden) = parts.act(|tx| {
        let unset = PARTS_IN.create(tx, 0, SEEN)?;
        Ok((part(tx, SEEN)?, unset, part(tx, HIDDEN)?))
    });
    // A hidden row answers as no row at all, never which field it holds.
    let shape = |principal, entity| {
        let view = parts.home.view(MAIN, principal, None).unwrap();
        let fields = view.fields(entity, &[SHAPE]).unwrap();
        fields.map(|(_, cells)| match &cells[..] {
            [DisclosedOptional::Present(cell)] => DisclosedOptional::Present(cell.to_vec()),
            [DisclosedOptional::Absent] => DisclosedOptional::Absent,
            _ => DisclosedOptional::Withheld,
        })
    };
    let one = DisclosedOptional::Present(vec![Value::Int(1)]);
    assert_eq!(shape(READER, set), Some(one.clone()));
    assert_eq!(shape(READER, unset), Some(DisclosedOptional::Absent));
    assert_eq!(shape(READER, hidden), None);
    assert_eq!(shape(ADMIN, hidden), Some(one));
}

#[test]
fn a_single_use_step_up_admits_once_and_its_spent_nonce_refuses_a_second_spend() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    admit(&parts, &[on_seen(1, BOB, &[Ability::Read, Ability::Write])]);
    let passkeys = FreshAuthIssuer::new(Passkeys);
    let policy = AuthChallengePolicy::new(60_000_000)
        .single_use()
        .trusting(&passkeys);
    let intent = IntentDigest::new([7; 32]);
    let step = StepUp {
        policy: &policy,
        intent,
        needed: Rights::of(&[Ability::Write]),
    };
    let now = parts.home.clock().unwrap();
    let proof = |who| step_up_proof(&passkeys, who, intent, SEEN, (42, now));
    let decide = |who, proof: Option<&FreshAuthProof>| {
        let view = parts.home.view(MAIN, who, None).unwrap();
        view.step_up(target, step, proof).unwrap()
    };
    let denied = |reason| FreshAuthDecision::Denied(reason);
    assert_eq!(decide(BOB, None), denied(DenialReason::FreshAuthRequired));
    assert_eq!(
        decide(READER, Some(&proof(READER))),
        denied(DenialReason::NotGranted)
    );
    let bob = proof(BOB);
    let (FreshAuthDecision::Allowed(first), FreshAuthDecision::Allowed(second)) =
        (decide(BOB, Some(&bob)), decide(BOB, Some(&bob)))
    else {
        panic!("a fresh, bound, covering proof is admitted");
    };
    parts.act(|tx| tx.spend_fresh_auth(BOB, intent, first));
    assert_eq!(
        decide(BOB, Some(&bob)),
        denied(DenialReason::FreshAuthRequired)
    );
    let again = parts
        .home
        .act(MAIN, |tx| tx.spend_fresh_auth(BOB, intent, second));
    assert!(matches!(
        again,
        Err(Error::Authz(worth_authz::Error::FreshAuthRefused {
            refusal: FreshAuthRefusal::AlreadySpent
        }))
    ));
}

#[test]
fn a_step_up_on_a_withheld_or_absent_entity_denies_alike() {
    let parts = Parts::new(blank());
    let hidden = parts.act(|tx| part(tx, HIDDEN));
    let absent = EntityId::new(PART, 4_242, 0);
    let passkeys = FreshAuthIssuer::new(Passkeys);
    let policy = AuthChallengePolicy::new(60_000_000).trusting(&passkeys);
    let intent = IntentDigest::new([3; 32]);
    let step = StepUp {
        policy: &policy,
        intent,
        needed: Rights::of(&[Ability::Read]),
    };
    let now = parts.home.clock().unwrap();
    let proof = step_up_proof(&passkeys, READER, intent, HIDDEN, (1, now));
    let view = parts.home.view(MAIN, READER, None).unwrap();
    let decide = |entity| view.step_up(entity, step, Some(&proof)).unwrap();
    let denied = FreshAuthDecision::Denied(DenialReason::NotGranted);
    assert_eq!((decide(hidden), decide(absent)), (denied, denied));
}

#[test]
fn a_write_of_a_rows_own_value_refuses_whoever_may_not_write_it() {
    let parts = Parts::new(blank());
    let (author, own) = parts.act(|tx| {
        // People sit apart from the assembly, which holds only its own.
        let author = tx.create(PERSON, 7, SEEN)?;
        let own = part(tx, SEEN)?;
        tx.relate(AUTHORED, own, author)?;
        Ok((author, own))
    });
    let writers = [Ability::Read, Ability::Write];
    admit(
        &parts,
        &[on_seen(1, author, &writers), on_seen(2, BOB, &writers)],
    );
    let rewrite = |who: EntityId| {
        let mut tx = parts.home.begin(MAIN, Some(who.into())).unwrap();
        tx.put(own, SHAPE, vec![Value::Int(1)]).unwrap();
        parts.home.commit(tx).into_result()
    };
    assert!(matches!(rewrite(READER), Err(Error::Authz(_))), "read-only");
    assert!(
        matches!(rewrite(author), Err(Error::Authz(_))),
        "its author"
    );
    let head = parts.home.branch(MAIN).unwrap().head();
    let receipt = rewrite(BOB).unwrap();
    assert!(!receipt.changed());
    assert_eq!(receipt.derived().evaluated, 0);
    assert_eq!(parts.home.branch(MAIN).unwrap().head(), head);
}
