use super::*;
use worth_query_ops::OpsLiveExt;

#[test]
fn hidden_edits_have_identical_transcripts_for_twins_across_purposes_and_revocation() {
    use super::super::super::fixture::SCOPE;
    use super::super::{shown, TopAccounts};
    use worth_query_decl::{Ability, PurposeId, Rights};
    use worth_query_host::{Grant, GrantTarget};

    let run = |hidden| {
        let World {
            home,
            editor,
            viewer,
            ..
        } = world();
        let row = insert(&editor, "visible", 1);
        let audit = PurposeId::new(3);
        let id = worth_query_host::grant_named(b"audit");
        let scope = GrantTarget::Scope(SCOPE);
        let rights = Rights::of(&[Ability::ReadSensitive]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(id, viewer.principal(), rights, scope).for_purpose(audit))
        })
        .unwrap();
        let open = |s: &worth_query_host::Session<super::super::Ledger>| {
            let (mut live, _) = held(s.live(TopAccounts, Pace::immediate()).unwrap());
            assert_eq!(live.poll(), Seen::Rows(1));
            live
        };
        let mut twins = [open(&viewer), open(&viewer)];
        let viewer = viewer.with_purpose(Some(audit));
        let mut privileged = [open(&viewer), open(&editor)];
        let mut transcript = Vec::new();
        if hidden {
            set(&editor, row, Account::RISK, 76);
        }
        for live in &mut twins {
            assert_eq!(live.poll(), Seen::Quiet);
            transcript.push((live.stats(), shown(live.rows())));
        }
        set(&editor, row, Account::RANK, 12);
        for live in &mut privileged {
            assert_eq!(live.poll(), Seen::Rows(1));
            assert_eq!(
                live.rows()[0].value(Account::RISK).unwrap().present(),
                Some(if hidden { 76 } else { 5 })
            );
        }
        for live in &mut twins {
            assert_eq!(live.poll(), Seen::Rows(1));
            assert!(live.rows()[0]
                .value(Account::RISK)
                .unwrap()
                .present()
                .is_none());
            transcript.push((live.stats(), shown(live.rows())));
        }
        home.govern(|tx| tx.revoke(scope, id)).unwrap();
        assert_eq!(privileged[0].poll(), Seen::Rows(1));
        assert_eq!(shown(privileged[0].rows()), shown(twins[0].rows()));
        transcript
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn following_twins_leave_a_fixed_branch_and_its_predicate_independent() {
    use super::super::OpenByCode;
    let World { editor, .. } = world();
    let row = insert(&editor, "bolt", 1);
    let branch = editor.branches().create("topic").unwrap();
    let streams = editor.live_streams().unwrap();
    let pace = Pace::immediate();
    let (mut fixed, _) = held(streams.live(OpenByCode { code: 1 }, pace).unwrap());
    let page = |code| held(editor.live(OpenByCode { code }, pace).unwrap()).0;
    let (mut a, mut b, mut other) = (page(1), page(1), page(2));
    for live in [&mut fixed, &mut a, &mut b] {
        assert_eq!(live.poll(), Seen::Rows(1));
    }
    assert_eq!(other.poll(), Seen::Rows(0));
    editor.branches().switch(branch).unwrap();
    set(&editor, row, Account::CODE, 2);
    assert_eq!(fixed.poll(), Seen::Quiet);
    assert_eq!(a.poll(), Seen::Rows(0));
    assert_eq!(b.poll(), Seen::Rows(0));
    assert_eq!(other.poll(), Seen::Rows(1));
    assert_eq!(other.rows()[0].entity(), row.id());
}
