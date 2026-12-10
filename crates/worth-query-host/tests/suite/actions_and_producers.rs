//! Declared actions, producers and branch rules take effect: an action
//! with an external effect never runs on a speculative branch and spends
//! its step-up in its own commit; an action writes only what it declares;
//! a producer's memo is reused only by a reader of the same disclosure;
//! and a branch named by a branch rule is protected from its creation.

use worth_query_decl::EntityRef;
use worth_query_host::{action_intent, Error, GrantTarget, ReadAccess, Reading, Session};

use super::fixture::{
    editor_home, guarded_home, issuer, part, principal, text, Cad, Invoice, Part, PartCount, Retag,
    Supplier, EDITOR, VIEWER,
};

fn bolt(session: &Session<Cad>) -> EntityRef<Part> {
    let (bolt, _) = session
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bolt", 1, 1)))
        .unwrap();
    bolt
}

fn proof(
    nonce: u64,
    session: &Session<Cad>,
    part: EntityRef<Part>,
) -> worth_query_host::FreshAuthProof {
    let intent = action_intent::<Invoice>(part.id());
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
        .batch()
        .action::<Invoice>(bolt.id(), Some(&proof(1, &editor, bolt)))
        .map(|_| ());
    assert!(
        matches!(
            refused,
            Err(Error::SpeculativeEffect {
                action: "cad.invoice"
            })
        ),
        "{refused:?}"
    );
    gesture
        .batch()
        .action::<Retag>(bolt.id(), None)
        .unwrap()
        .run(|_| Ok(()))
        .unwrap();
    gesture.cancel().unwrap();
}

#[test]
fn a_protected_action_spends_its_proof_in_its_own_commit() {
    let home = guarded_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&editor);
    let missing = editor
        .batch()
        .unwrap()
        .action::<Invoice>(bolt.id(), None)
        .map(|_| ());
    assert!(
        matches!(missing, Err(Error::StepUpRequired(_))),
        "{missing:?}"
    );
    let once = proof(7, &editor, bolt);
    let invoice = |proof| {
        (editor.batch().unwrap())
            .action::<Invoice>(bolt.id(), Some(proof))?
            .run(|w| w.set(bolt, Part::X, 2))
            .map(|_| ())
    };
    invoice(&once).unwrap();
    let replayed = invoice(&once);
    assert!(
        matches!(replayed, Err(Error::StepUpRequired(_))),
        "{replayed:?}"
    );
}

#[test]
fn an_action_writes_only_the_rows_it_declares() {
    let (_home, editor) = editor_home();
    let bolt = bolt(&editor);
    let strayed = (editor.batch().unwrap())
        .action::<Retag>(bolt.id(), None)
        .unwrap()
        .run(|w| w.set(bolt, Part::X, 5))
        .map(|_| ());
    assert!(
        matches!(
            strayed,
            Err(Error::UndeclaredWrite {
                action: "cad.retag",
                wrote: "cad.part"
            })
        ),
        "{strayed:?}"
    );
    assert_eq!(
        editor.read(bolt).unwrap().value(Part::X).unwrap().present(),
        Some(1)
    );
    let supplier = (editor.batch().unwrap())
        .action::<Retag>(bolt.id(), None)
        .unwrap()
        .run(|w| w.insert_home(Supplier { name: text("acme") }))
        .map(|_| ());
    assert!(
        matches!(
            supplier,
            Err(Error::UndeclaredWrite {
                action: "cad.retag",
                wrote: "cad.supplier"
            })
        ),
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
            snapshot
                .memoized::<PartCount>(Reading::of(b"all"), |_| Ok(1))
                .unwrap()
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
    let direct = (editor.batch().unwrap())
        .run(|w| w.insert(part("late", 1, 1)))
        .map(|_| ());
    assert!(matches!(direct, Err(Error::Authz(_))), "{direct:?}");
    editor.branches().switch(worth_query_host::MAIN).unwrap();
    let deleted = editor.branches().delete("release/1.0");
    assert!(matches!(deleted, Err(Error::Authz(_))), "{deleted:?}");
    let scratch = editor.branches().create("scratch").unwrap();
    editor.branches().switch(scratch).unwrap();
    editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("free", 1, 1)))
        .unwrap();
}
