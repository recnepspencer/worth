//! Conditional writes and the disclosed first-parent history they leave.

use worth_query_host::{
    Acted, CursorKey, Error, GrantTarget, Home, HomeConfig, HomeId, PurposeId, RamDisk, RamMedia,
    Run, MAIN,
};

use super::fixture::{clock, editor_home, grant, part, principal, Cad, Edit, Part, EDITOR, VIEWER};

#[test]
fn a_head_move_during_the_draft_refuses_the_whole_write_without_retry() {
    let (home, editor) = editor_home();
    let who = editor.principal();
    let peer = home.session(who).unwrap();
    let initial = editor.expected_head().unwrap();
    let (row, _) = editor
        .act_expected::<Edit, _>(initial, who, None, |w| {
            w.summary("created");
            w.insert(part("entry", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let expected = editor.expected_head().unwrap();
    let mut attempts = 0;
    let refused = editor.try_act_expected::<Edit, _, Error>(expected, who, None, |w| {
        attempts += 1;
        w.set(row, Part::Y, 20)?;
        peer.act::<Edit, _>(Run::Fresh, who, None, |other| other.set(row, Part::X, 10))?
            .executed()?;
        Ok(())
    });
    assert!(matches!(refused, Err(Error::HeadMoved { branch: MAIN })));
    assert_eq!(attempts, 1);
    let now = editor.pin().unwrap();
    let read = now.row(row).unwrap();
    assert_eq!((read.x, read.y), (10, 0));
    let revisions = now.why_changed(row, Part::Y, 2).unwrap();
    assert_eq!(revisions.len(), 1);
    let first = &revisions[0];
    assert_eq!(
        (first.commit, first.actor, first.after),
        (expected.head(), Some(who), Some(0))
    );
    assert_eq!(first.summary, "created");
    assert_eq!(
        first.at,
        editor
            .commit_info(first.commit)
            .unwrap()
            .unwrap()
            .timestamp()
    );
    assert!(matches!(
        editor.act_expected::<Edit, ()>(expected, who, None, |_| panic!("stale draft ran")),
        Err(Error::HeadMoved { .. })
    ));
    let token = editor.expected_head().unwrap();
    let other = editor.branches().create("other").unwrap();
    peer.branches().switch(other).unwrap();
    assert!(matches!(
        peer.act_expected::<Edit, _>(token, who, None, |w| w.set(row, Part::X, 42)),
        Err(Error::HeadMoved { .. })
    ));
    assert_eq!(peer.pin().unwrap().row(row).unwrap().x, 10);
}

#[test]
fn snapshot_diff_requires_one_home_principal_and_purpose() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let other = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let audit = home
        .session(editor.principal())
        .unwrap()
        .with_purpose(Some(PurposeId::new(2)));
    let config = HomeConfig::new(
        HomeId::from_bytes([88; 16]),
        clock(),
        CursorKey::new([1; 32]),
    );
    let config = config.action_issuer::<super::fixture::Invoice, _>(super::fixture::issuer());
    let foreign = Home::<Cad>::open(RamMedia::new(&RamDisk::new()), config)
        .unwrap()
        .0;
    let who = foreign.governance().register_principal(b"editor").unwrap();
    grant(&foreign, ("branch", who), EDITOR, GrantTarget::Branch(MAIN));
    let elsewhere = foreign.session(who).unwrap();
    for session in [other, audit, elsewhere] {
        assert!(matches!(
            pin.diff_from(&session.pin().unwrap()),
            Err(Error::ForeignView)
        ));
    }
}

#[test]
fn field_history_requires_a_handle_of_the_same_entity() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/field_history_wrong_entity.rs");
}
