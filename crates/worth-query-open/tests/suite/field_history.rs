//! Conditional writes and the disclosed first-parent history they leave.

use crate::suite::fixture::cad;
use worth_query_decl::PurposeId;
use worth_query_host::{Acted, Error, GrantTarget, HomeId, Run, RunKey, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

use super::fixture::{
    clock, editor_home, grant, part, principal, ApplyBatch, Cad, Edit, Part, EDITOR, VIEWER,
};

#[test]
fn a_head_move_during_the_draft_refuses_the_whole_write_without_retry() {
    let (home, editor) = editor_home();
    let who = editor.principal();
    let peer = home.session(who).unwrap();
    let initial = *editor.durable_shown().unwrap().head();
    let (row, _) = editor
        .act(
            worth_query_host::Run::reviewed(
                &initial,
                RunKey::unbounded([1; 32]),
                who,
                ApplyBatch {},
            ),
            |w, _| {
                w.summary("created");
                w.insert(part("entry", 0, 0))
            },
        )
        .and_then(Acted::executed)
        .unwrap();
    let expected = *editor.durable_shown().unwrap().head();
    let mut attempts = 0;
    let refused = editor.try_act::<_, _, Error>(
        worth_query_host::Run::reviewed(&expected, RunKey::unbounded([2; 32]), who, ApplyBatch {}),
        |w, _| {
            attempts += 1;
            w.set(row, Part::Y, 20)?;
            peer.act(Run::fresh(who, Edit {}), |other, _| {
                other.set(row, Part::X, 10)
            })?
            .executed()?;
            Ok(())
        },
    );
    assert!(matches!(refused, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
    assert_eq!(attempts, 1);
    let now = editor.pin().unwrap();
    let read = now.view(row).unwrap();
    assert_eq!((read.x, read.y), (10, 0));
    let revisions = now.why_changed(row, Part::Y, 2).unwrap();
    assert_eq!(revisions.len(), 1);
    let first = &revisions[0];
    assert_eq!(
        (first.commit, first.actor, first.after),
        (expected.position().head(), Some(who), Some(0))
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
        editor.act(worth_query_host::Run::reviewed(&expected, RunKey::unbounded([2; 32]), who, ApplyBatch {}),
            |_, _| -> Result<(), Error> { panic!("stale draft ran") }
        ),
        Err(ref e) if e.code() == "REL_HEAD_MOVED"));
    let token = *editor.durable_shown().unwrap().head();
    let other = editor.branches().create("other").unwrap();
    peer.branches().switch(other).unwrap();
    assert!(matches!(
        peer.act(worth_query_host::Run::reviewed(&token, RunKey::unbounded([3; 32]), who, ApplyBatch {}),  |w, _| w
            .set(row, Part::X, 42)),
        Err(ref e) if e.code() == "REL_HEAD_MOVED"));
    assert_eq!(peer.pin().unwrap().view(row).unwrap().x, 10);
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
    let foreign = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .open()
    .unwrap()
    .0;
    let who = foreign
        .govern(|tx| tx.set_principal(b"editor", true))
        .unwrap()
        .0;
    grant(&foreign, ("branch", who), EDITOR, GrantTarget::Branch(MAIN));
    let elsewhere = foreign.session(who).unwrap();
    for session in [other, audit, elsewhere] {
        let earlier = session.pin().unwrap();
        assert!(matches!(pin.diff_from(&earlier), Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
        assert!(matches!(
            pin.edge_diff_from(&earlier),
            Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
    }
}

fn resize(
    editor: &worth_query_host::Session<super::fixture::Drive>,
    doc: worth_query_decl::EntityRef<super::fixture::Doc>,
    size: i64,
) {
    use super::fixture::{Doc, DriveEdit};
    editor
        .act(Run::fresh(editor.principal(), DriveEdit {}), |w, _| {
            w.set(doc, Doc::SIZE, size)
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn a_document_leaving_the_view_has_the_same_diff_with_or_without_a_hidden_edit() {
    use super::fixture::Docs;
    use super::posture_isolation::{drive, refile};
    use worth_query_host::ChangeKind;
    let observe = |edit| {
        let (home, editor, reader, (first, second, doc)) = drive();
        let fork = editor.branches().create("other").unwrap();
        grant(
            &home,
            ("reader@other", reader.principal()),
            &[],
            GrantTarget::Branch(fork),
        );
        let earlier = reader.pin().unwrap();
        editor.branches().switch(fork).unwrap();
        refile(&editor, doc, (first, second));
        if edit {
            resize(&editor, doc, 9);
        }
        let later = reader
            .pin_at(worth_query_host::PinTarget::Branch(fork))
            .unwrap();
        assert_eq!(earlier.query(Docs).unwrap().rows().len(), 1);
        assert!(later.query(Docs).unwrap().rows().is_empty());
        let changes = |diff: Vec<worth_query_host::RowChange>| {
            diff.into_iter()
                .filter(|row| row.entity == doc.id())
                .map(|row| row.kind)
                .collect::<Vec<_>>()
        };
        let removed = changes(later.diff_from(&earlier).unwrap());
        let inserted = changes(earlier.diff_from(&later).unwrap());
        editor.branches().switch(MAIN).unwrap();
        refile(&editor, doc, (first, second));
        assert!(earlier.query(Docs).unwrap().rows().is_empty());
        assert!(later.diff_from(&earlier).unwrap().is_empty());
        (removed, inserted)
    };
    let baseline = observe(false);
    assert_eq!(baseline, observe(true));
    assert_eq!(
        baseline,
        (vec![ChangeKind::Removed], vec![ChangeKind::Inserted])
    );
}

#[test]
fn hidden_revisions_do_not_consume_the_visible_history_limit() {
    use super::fixture::{Doc, Docs};
    use super::posture_isolation::{drive, refile};
    let observe = |edit| {
        let (home, editor, reader, (first, second, doc)) = drive();
        grant(
            &home,
            ("accounts", reader.principal()),
            VIEWER,
            GrantTarget::Branch(MAIN),
        );
        let initial = reader.pin().unwrap().commit();
        refile(&editor, doc, (first, second));
        if edit {
            resize(&editor, doc, 9);
            resize(&editor, doc, 7);
        }
        assert!(reader.pin().unwrap().query(Docs).unwrap().rows().is_empty());
        refile(&editor, doc, (second, first));
        let pin = reader.pin().unwrap();
        let history = |limit| {
            pin.why_changed(doc, Doc::SIZE, limit)
                .unwrap()
                .into_iter()
                .map(|r| (r.commit, r.after))
                .collect::<Vec<_>>()
        };
        assert_eq!(history(10), [(initial, Some(7))]);
        history(1)
    };
    let visible = observe(false);
    assert_eq!(visible.len(), 1);
    assert_eq!(observe(true), visible);
}
