//! Declared actions, producers and branch rules take effect: an action
//! with an external effect never runs on a speculative branch and spends
//! its step-up in its own commit; an action writes only what it declares;
//! a producer's memo is reused only by a reader of the same disclosure;
//! and a branch named by a branch rule is protected from its creation.

mod swallowed_stops;

use crate::suite::one_job::AskOnce;
use worth_query_decl::EntityRef;
use worth_query_host::{action_intent, Acted, Error, GrantTarget, Run, Session, SnapshotRead};

use super::fixture::{
    editor_home, guarded_home, issuer, part, principal, text, Cad, Count, Edit, Invoice, Part,
    PartCount, Retag, Stray, Supplier, EDITOR, VIEWER,
};

fn bolt(session: &Session<Cad>) -> EntityRef<Part> {
    let (bolt, _) = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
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
        .act(
            Run::fresh(bolt, Invoice { part: bolt }).with_proof(&proof(1, &editor, bolt)),
            |_, _| Ok(()),
        )
        .map(|_| ());
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_SPECULATIVE_EFFECT"),
        "{refused:?}"
    );
    gesture
        .act(
            Run::fresh(
                bolt,
                Retag {
                    region: EntityRef::keyed(worth_query_decl::ScopeKey::DEFAULT, b"region"),
                },
            ),
            |_, _| Ok(()),
        )
        .and_then(Acted::executed)
        .unwrap();
    gesture.cancel().unwrap();
}

#[test]
fn a_request_key_binds_the_typed_action_input() {
    let (_home, editor) = editor_home();
    let subject = bolt(&editor);
    let key = worth_query_host::RunKey::unbounded([13; 32]);
    let run = |name: &[u8]| {
        let region = EntityRef::keyed(worth_query_decl::ScopeKey::DEFAULT, name);
        Run::fresh(subject, Retag { region }).with_request_key(key)
    };
    let (region, _) = editor
        .act(run(b"east"), |_, input| Ok(input.region))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        region,
        EntityRef::keyed(worth_query_decl::ScopeKey::DEFAULT, b"east")
    );
    let retry =
        |name: &[u8]| editor.act(run(name), |_, _| Err::<(), _>(Error::release_unavailable()));
    assert!(matches!(retry(b"east"), Ok(Acted::Replayed { .. })));
    assert!(matches!(retry(b"west"), Ok(Acted::Conflict)));
}

#[test]
fn a_protected_action_spends_its_proof_in_its_own_commit() {
    let home = guarded_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let bolt = bolt(&editor);
    let missing = editor
        .act(Run::fresh(bolt, Invoice { part: bolt }), |_, _| Ok(()))
        .map(|_| ());
    assert!(
        matches!(missing, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "{missing:?}"
    );
    let once = proof(7, &editor, bolt);
    let invoice = |proof| {
        editor
            .act(
                Run::fresh(bolt, Invoice { part: bolt }).with_proof(proof),
                |w, _| w.set(bolt, Part::X, 2),
            )
            .and_then(Acted::executed)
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
        .act(Run::fresh(bolt, Stray {}), |w, _| w.set(bolt, Part::X, 5))
        .and_then(Acted::executed)
        .map(|_| ());
    assert!(
        matches!(
            strayed,
            Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"),
        "{strayed:?}"
    );
    assert_eq!(editor.pin().unwrap().view(bolt).unwrap().x, 1);
    let supplier = editor
        .act(Run::fresh(bolt, Stray {}), |w, _| {
            w.insert_home(Supplier { name: text("acme") })
        })
        .and_then(Acted::executed)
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
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("late", 1, 1))
        })
        .and_then(Acted::executed)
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
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("free", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
}
