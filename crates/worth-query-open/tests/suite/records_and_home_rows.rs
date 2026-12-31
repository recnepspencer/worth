//! Records and rows outside every branch: an aspect record is exclusive
//! with its group and disclosed like its row; a keyed home record and a
//! home entity are shared by every branch and never rewind; and a branch
//! row keeps the home entity it names alive.

use worth_query_decl::{lowering::DisclosedField, Ability, PurposeId, Rights, Value};
use worth_query_host::{Acted, Grant, GrantTarget, Run, SnapshotRead, MAIN};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsSessionExt;

use super::fixture::{
    editor_home, entrant, part, principal, text, Drafted, Edit, Order, Released, Supplier, Unit,
    VIEWER,
};

#[test]
fn an_aspect_record_is_exclusive_with_its_group_and_disclosed_like_its_row() {
    let (home, editor) = editor_home();
    let (bolt, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            let bolt = w.insert(part("bolt", 1, 1))?;
            w.set_aspect(bolt, Some(Drafted { by: text("ada") }))?;
            Ok(bolt)
        })
        .and_then(Acted::executed)
        .unwrap();
    let drafted = editor
        .pin()
        .unwrap()
        .aspect::<Drafted>(bolt)
        .unwrap()
        .unwrap();
    assert_eq!(drafted.decode().unwrap().by, text::<16>("ada"));
    let both = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.set_aspect(bolt, Some(Released { lot: 9 }))
        })
        .and_then(Acted::executed);
    assert!(
        both.is_err(),
        "drafted and released are one_of the stage group"
    );
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.set_aspect::<Drafted>(bolt, None)?;
            w.set_aspect(bolt, Some(Released { lot: 9 }))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(editor
        .pin()
        .unwrap()
        .aspect::<Drafted>(bolt)
        .unwrap()
        .is_none());
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let released = viewer
        .pin()
        .unwrap()
        .aspect::<Released>(bolt)
        .unwrap()
        .unwrap();
    assert_eq!(
        released.field(Released::LOT),
        Some(&DisclosedField::Withheld)
    );
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger.pin().unwrap().aspect::<Released>(bolt).map(|_| ());
    assert!(
        matches!(hidden, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
        "{hidden:?}"
    );
}

#[test]
fn a_keyed_home_record_is_shared_by_every_branch_and_never_rewinds() {
    let (home, editor) = editor_home();
    let unit = |per_metre| Unit {
        code: text("mm"),
        per_metre,
        supplier: Some(text("acme")),
    };
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.put_record(unit(1000))
        })
        .and_then(Acted::executed)
        .unwrap();
    let side = editor.branches().create("side").unwrap();
    editor.branches().switch(side).unwrap();
    assert!(editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| w
            .put_record(unit(1001)))
        .is_err());
    let live = home.session(editor.principal()).unwrap();
    live.act(Run::fresh(editor.principal(), Edit {}), |w, _| {
        w.put_record(unit(1001))
    })
    .and_then(Acted::executed)
    .unwrap();
    let key = [Value::text("mm")];
    assert_eq!(
        editor
            .record::<Unit>(&key)
            .unwrap()
            .unwrap()
            .decode()
            .unwrap()
            .per_metre,
        1001
    );
    editor.branches().switch(worth_query_host::MAIN).unwrap();
    let read = editor.record::<Unit>(&key).unwrap().unwrap();
    assert_eq!(
        read.decode().unwrap().per_metre,
        1001,
        "one record across branches"
    );
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let seen = viewer.record::<Unit>(&key).unwrap().unwrap();
    assert_eq!(seen.field(Unit::SUPPLIER), Some(&DisclosedField::Withheld));
    let written = viewer
        .act(Run::fresh(viewer.principal(), Edit {}), |w, _| {
            w.put_record(unit(1))
        })
        .and_then(Acted::executed);
    assert!(
        matches!(written, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{written:?}"
    );
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete_record::<Unit>(&key)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(editor.record::<Unit>(&key).unwrap().is_none());
}

#[test]
fn a_home_entity_lives_while_a_branch_row_references_it() {
    let (_home, editor) = editor_home();
    let ((acme, order), _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            let acme = w.insert(Supplier { name: text("acme") })?;
            Ok((acme, w.insert(Order { supplier: acme })?))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        editor.home_row(acme).unwrap().decode().unwrap().name,
        text::<32>("acme")
    );
    let early = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(acme)
        })
        .and_then(Acted::executed);
    assert!(early.is_err(), "an order still names the supplier");
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(order)
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(acme)
        })
        .and_then(Acted::executed)
        .unwrap();
    let gone = editor.home_row(acme).map(|_| ());
    assert!(
        matches!(gone, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
        "{gone:?}"
    );
    let gesture = editor.begin_gesture().unwrap();
    let speculative = gesture
        .act(
            Run::fresh(gesture.pin().unwrap().principal(), Edit {}),
            |w, _| {
                w.insert(Supplier {
                    name: text("draft"),
                })
            },
        )
        .and_then(Acted::executed)
        .map(|_| ());
    assert!(
        matches!(speculative, Err(ref e) if e.code() == "HOST_SPECULATIVE_EFFECT"),
        "{speculative:?}"
    );
    gesture.cancel().unwrap();
}

#[test]
fn a_home_record_is_read_only_by_a_principal_that_may_enter_the_branch() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.put_record(Unit {
                code: text("mm"),
                per_metre: 1000,
                supplier: None,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    // Read on main without entering it reads no record.
    let outsider = home
        .govern(|tx| tx.set_principal(b"outsider", true))
        .unwrap()
        .0;
    let id = worth_query_host::grant_named(b"outsider@main");
    let read = Rights::of(&[Ability::Read]);
    home.govern(|tx| tx.grant(&Grant::allow(id, outsider, read, GrantTarget::Branch(MAIN))))
        .unwrap();
    let key = [Value::text("mm")];
    let refused = home
        .session(outsider)
        .unwrap()
        .record::<Unit>(&key)
        .map(drop);
    assert!(
        matches!(refused.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Authz(denied))
            if matches!(**denied, worth_authz::Error::MissingRight { ability: Ability::Enter, .. })),
        "{refused:?}"
    );
}

#[test]
fn a_write_allowed_only_for_a_purpose_puts_no_home_record() {
    let (home, editor) = editor_home();
    let audit = PurposeId::new(4);
    let clerk = entrant(&home, "clerk");
    let id = worth_query_host::grant_named(b"clerk writes for audit");
    let write = Rights::of(&[Ability::Write]);
    let bound = Grant::allow(id, clerk, write, GrantTarget::Branch(MAIN)).for_purpose(audit);
    home.govern(|tx| tx.grant(&bound)).unwrap();
    let auditing = home.session(clerk).unwrap().with_purpose(Some(audit));
    let refused = auditing
        .act(Run::fresh(auditing.principal(), Edit {}), |w, _| {
            w.put_record(Unit {
                code: text("mm"),
                per_metre: 1000,
                supplier: None,
            })
        })
        .and_then(Acted::executed)
        .map(drop);
    assert!(
        matches!(refused.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Authz(denied))
            if matches!(**denied, worth_authz::Error::MissingRight { ability: Ability::Write, .. })),
        "a purpose narrows reading only: {refused:?}"
    );
    let key = [Value::text("mm")];
    assert!(
        editor.record::<Unit>(&key).unwrap().is_none(),
        "nothing was put"
    );
}
