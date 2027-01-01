//! Declared actions, producers and branch rules take effect: an action
//! with an external effect never runs on a speculative branch and spends
//! its step-up in its own commit; an action writes only what it declares;
//! a producer's memo is reused only by a reader of the same disclosure;
//! and a branch named by a branch rule is protected from its creation.

mod swallowed_stops;

use crate::suite::one_job::AskOnce;
use worth_query_decl::EntityRef;
use worth_query_host::{GrantTarget, Session};

use super::fixture::{
    editor_home, guarded_home, issuer, principal, text, Cad, Count, InsertPart, Invoice, Part,
    PartCount, Retag, Stray, StrayOp, TextKey, EDITOR, VIEWER,
};

fn bolt(session: &Session<Cad>) -> EntityRef<Part> {
    session
        .act(InsertPart {
            scope: None,
            name: text("bolt"),
            x: 1,
            y: 1,
        })
        .unwrap()
}

fn proof(
    nonce: u64,
    session: &Session<Cad>,
    part: EntityRef<Part>,
    set_x: Option<i64>,
) -> worth_query_host::FreshAuthProof {
    let intent = session
        .plan(Invoice {
            part,
            set_x,
            set_cost: None,
        })
        .unwrap()
        .intent();
    let target = [GrantTarget::Entity(part.id())];
    issuer()
        .issue(&nonce, session.principal(), intent, target)
        .unwrap()
}

#[test]
fn an_external_effect_never_runs_on_an_unadopted_gesture() {
    let home = guarded_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&editor);
    let gesture = editor.begin_gesture().unwrap();
    let refused = gesture
        .execute(
            &gesture
                .plan(Invoice {
                    part: bolt,
                    set_x: None,
                    set_cost: None,
                })
                .unwrap(),
            None,
        )
        .map(|_| ());
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_SPECULATIVE_EFFECT"),
        "{refused:?}"
    );
    gesture
        .act(Retag {
            region: EntityRef::keyed(worth_query_decl::ScopeKey::DEFAULT, &TextKey::new("region"))
                .unwrap(),
            tags: None,
        })
        .unwrap();
    gesture.cancel().unwrap();
}

#[test]
fn a_request_key_binds_the_typed_action_input() {
    let (_home, editor) = editor_home();
    let _subject = bolt(&editor);
    let key = worth_query_host::IdempotencyKey::unbounded([13; 32]);
    let run = |name: &str| {
        let region =
            EntityRef::keyed(worth_query_decl::ScopeKey::DEFAULT, &TextKey::new(name)).unwrap();
        editor.act_keyed(key, Retag { region, tags: None })
    };
    let region = run("east").unwrap();
    assert_eq!(
        region,
        EntityRef::keyed(worth_query_decl::ScopeKey::DEFAULT, &TextKey::new("east")).unwrap()
    );
    let retry = run;
    assert_eq!(retry("east").unwrap(), region);
    assert!(matches!(
        retry("west"),
        Err(worth_query_host::Refused::IdempotencyConflict {})
    ));
}

#[test]
fn a_protected_action_spends_its_proof_in_its_own_commit() {
    let home = guarded_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&editor);
    let missing = editor
        .act(Invoice {
            part: bolt,
            set_x: None,
            set_cost: None,
        })
        .map(|_| ());
    assert!(
        matches!(missing, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "{missing:?}"
    );
    let once = proof(7, &editor, bolt, Some(2));
    let invoice = |proof| {
        editor
            .execute(
                &editor
                    .plan(Invoice {
                        part: bolt,
                        set_x: Some(2),
                        set_cost: None,
                    })
                    .unwrap(),
                Some(proof),
            )
            .map(|_| ())
    };
    invoice(&once).unwrap();
    let replayed = invoice(&once);
    assert!(
        matches!(replayed, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "{replayed:?}"
    );
}

#[test]
fn an_action_writes_only_the_rows_it_declares() {
    let (_home, editor) = editor_home();
    let bolt = bolt(&editor);
    let strayed = editor
        .act(Stray {
            op: StrayOp::SetPartX(bolt, 5),
        })
        .map(|_| ());
    assert!(
        matches!(
            strayed,
            Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"),
        "{strayed:?}"
    );
    assert_eq!(editor.pin().unwrap().view(bolt).unwrap().x, 1);
    let supplier = editor
        .act(Stray {
            op: StrayOp::InsertSupplier,
        })
        .map(|_| ());
    assert!(
        matches!(
            supplier,
            Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"),
        "an action confines home rows too: {supplier:?}"
    );
}

#[test]
fn a_producer_memo_is_reused_only_under_the_same_disclosure() {
    let (home, editor) = editor_home();
    bolt(&editor);
    let count = |session: &Session<Cad>| {
        let snapshot = session.pin().unwrap();
        super::fixture::observed(&home, || {
            snapshot.once::<PartCount>(Count::Constant(1)).unwrap()
        })
    };
    assert_eq!(count(&editor), (1, super::fixture::Memo::Produced));
    assert_eq!(count(&editor), (1, super::fixture::Memo::Reused));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert_eq!(
        count(&viewer).1,
        super::fixture::Memo::Produced,
        "a narrower view never reuses"
    );
}

#[test]
fn a_branch_named_by_a_branch_rule_is_protected_from_its_creation() {
    let (_home, editor) = editor_home();
    let release = editor.branches().create("release/1.0").unwrap();
    editor.branches().switch(release).unwrap();
    let direct = editor
        .act(InsertPart {
            scope: None,
            name: text("late"),
            x: 1,
            y: 1,
        })
        .map(|_| ());
    assert!(
        matches!(direct, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{direct:?}"
    );
    editor.branches().switch(worth_query_host::MAIN).unwrap();
    let deleted = editor.branches().delete("release/1.0");
    assert!(
        matches!(deleted, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{deleted:?}"
    );
    let scratch = editor.branches().create("scratch").unwrap();
    editor.branches().switch(scratch).unwrap();
    editor
        .act(InsertPart {
            scope: None,
            name: text("free"),
            x: 1,
            y: 1,
        })
        .unwrap();
}

#[test]
fn step_up_checks_the_lean_action_vector() {
    use super::lean_vectors::{definition, items, numbers};
    use worth_query_decl::lowering::WorthRow;
    let lean = include_str!("../../../../proofs/lean/SsoSoundness/StepUpSoundness.lean");
    let home = guarded_home();
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = bolt(&session);
    let invoice = |x| Invoice {
        part,
        set_x: Some(x),
        set_cost: None,
    };
    let cases = items(definition(lean, "actionVector"));
    assert!(!cases.is_empty());
    for case in cases {
        let [issued, submitted]: [_; 2] = numbers(case).try_into().unwrap();
        let issued = i64::try_from(issued).unwrap();
        let submitted = i64::try_from(submitted).unwrap();
        let slots = invoice(issued).into_slots().unwrap();
        let payload = worth_value::encode_column(&slots).unwrap();
        // Reproduce the six canonical plan frames independently of the host.
        use worth_id::{derive, Derivation, Domain};
        let hash = |data: &[u8]| derive(Domain::ActionPlan, &[data]);
        let expected = Derivation::new(Domain::ActionPlan)
            .framed(b"plan/v1")
            .fixed(&hash(b"cad.core"))
            .fixed(
                &Derivation::new(Domain::ActionPlan)
                    .framed(b"cad.invoice")
                    .fixed(&1_u16.to_le_bytes())
                    .finish(),
            )
            .fixed(&hash(&part.id().to_le_bytes()))
            .fixed(&hash(payload.as_bytes()))
            .fixed(&hash(&[]))
            .fixed(&hash(&[]))
            .finish();
        let proof = proof(7, &session, part, Some(issued));
        assert_eq!(proof.intent().as_bytes(), &expected);
        let result = session
            .with((&session.plan(invoice(submitted)).unwrap(), Some(&proof)))
            .and_then(|proposal| {
                proposal
                    .settled()?
                    .1
                    .into_inspected(|(), pin| Ok(pin.view(part)?.x))
            });
        match items(case).last().copied() {
            Some("true") => assert_eq!(result.unwrap(), submitted),
            Some("false") => {
                assert!(matches!(result, Err(e) if e.step_up_subject() == Some(part.id())))
            }
            _ => panic!("invalid Lean admission case {case}"),
        }
    }
}

#[test]
fn a_proposed_world_publishes_only_the_input_authorized_by_step_up() {
    let home = guarded_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = bolt(&editor);
    let once = proof(7, &editor, part, Some(2));
    let propose = |x| {
        let input = Invoice {
            part,
            set_x: Some(x),
            set_cost: None,
        };
        editor
            .with((&editor.plan(input).unwrap(), Some(&once)))
            .and_then(|proposal| proposal.inspect(|(), world| Ok(world.view(part)?.x)))
    };
    assert!(matches!(propose(3), Err(e) if e.step_up_subject() == Some(part.id())));
    let (seen, proposed) = propose(2).unwrap().settled().unwrap();
    assert_eq!(seen, 2);
    assert_eq!(editor.pin().unwrap().view(part).unwrap().x, 1);
    proposed.publish().unwrap();
    assert_eq!(editor.pin().unwrap().view(part).unwrap().x, seen);
    assert!(matches!(propose(2), Err(e) if e.step_up_subject() == Some(part.id())));
}
