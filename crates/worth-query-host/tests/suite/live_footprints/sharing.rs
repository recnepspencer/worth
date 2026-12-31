//! A single audience can share disclosure work, never another query's
//! callback, delivery window, pacing or count of missed commits.
use super::super::fixture::{text, Seen};
use super::{held, insert, set, world, Account, Codes, Labels, World};
use std::sync::atomic::Ordering::SeqCst;
use worth_query_host::Pace;

#[test]
fn sibling_patch_decoders_always_borrow_distinct_values() {
    use super::{with_entry_patches, Entry, Intervening::*};

    for edit in [None, WithheldField, HiddenRow] {
        with_entry_patches(edit, |patches| {
            let [a, b] = patches.each_ref().map(|patch| {
                let amount = patch.get(Entry::AMOUNT).unwrap().unwrap();
                assert_eq!(amount.present(), Some(42));
                let (_, cell) = patch
                    .iter()
                    .find(|(at, _)| *at == Entry::AMOUNT.index())
                    .unwrap();
                cell.unwrap().value().unwrap()
            });
            assert!(!std::ptr::eq(a, b), "{edit:?}");
        });
    }
}

#[test]
fn sibling_patch_iterators_own_their_text_and_additive_set_bytes() {
    use super::{with_entry_patches, Entry, Intervening::*};
    use std::sync::Arc;
    use worth_query_decl::Value;
    use worth_query_host::FieldPatch;

    fn payloads(patch: &FieldPatch<Entry>) -> (&Arc<str>, &[u8]) {
        let value = |index| {
            let (_, field) = patch.iter().find(|(at, _)| *at == index).unwrap();
            field.unwrap().value().unwrap()
        };
        let Value::Text(label) = value(Entry::LABEL.index()) else {
            panic!("expected text")
        };
        let Value::Bytes(tags) = value(Entry::TAGS.index()) else {
            panic!("expected set bytes")
        };
        assert_eq!(&**label, "updated");
        assert_eq!(
            patch.get(Entry::TAGS).unwrap().unwrap().present(),
            Some([1, 2].into())
        );
        (label, tags.as_bytes())
    }
    for edit in [None, WithheldField, HiddenRow] {
        with_entry_patches(edit, |[a, b]| {
            let (label, tags) = payloads(&a);
            for other in [&b, &a.clone()] {
                let (other_label, other_tags) = payloads(other);
                assert_eq!(Arc::strong_count(label), 1, "{edit:?}");
                assert_eq!(Arc::strong_count(other_label), 1, "{edit:?}");
                assert!(!Arc::ptr_eq(label, other_label), "{edit:?}");
                assert_eq!(tags, other_tags);
                assert!(!std::ptr::eq(tags, other_tags), "{edit:?}");
            }
        });
    }
}

#[test]
fn disjoint_fields_wake_and_lag_exactly_as_their_standalone_queries() {
    let World {
        home,
        viewer,
        editor,
        ..
    } = world();
    let row = insert(&editor, "one", 1);
    let shared = viewer.live_streams().unwrap();
    let pace = Pace::immediate();
    let (mut a, wa) = held(shared.live(Codes, pace).unwrap());
    let (mut b, wb) = held(shared.live(Labels, pace).unwrap());
    assert_eq!(home.census().unwrap().live_subscriptions, 1);
    let (mut alone, w_alone) = held(viewer.live(Labels, pace).unwrap());
    assert_eq!(a.poll(), Seen::Rows(1));
    assert_eq!(b.poll(), alone.poll());
    let before = b.stats();
    set(&editor, row, Account::CODE, 2);
    assert_eq!(wa.load(SeqCst), 1);
    assert_eq!(wb.load(SeqCst), 0);
    assert_eq!(a.poll(), Seen::Rows(1));
    assert_eq!(b.poll(), Seen::Quiet);
    assert_eq!(b.stats(), before);
    // An unpolled A overflows the default 256-entry window. B polls
    // first and must not steal A's pending lag or inherit it.
    for code in 3..270 {
        set(&editor, row, Account::CODE, code);
    }
    assert_eq!(b.poll(), alone.poll());
    assert_eq!(b.stats(), alone.stats());
    assert_eq!(b.stats(), before);
    assert_eq!(wb.load(SeqCst), w_alone.load(SeqCst));
    set(&editor, row, Account::LABEL, text("two"));
    assert_eq!(wb.load(SeqCst), 1);
    assert_eq!(a.poll(), Seen::Rows(1));
    let rearmed = wa.load(SeqCst);
    set(&editor, row, Account::CODE, 300);
    assert_eq!(wa.load(SeqCst), rearmed + 1);
    assert_eq!(b.poll(), alone.poll());
    assert_eq!(b.stats(), alone.stats());
    drop(a);
    let wakes = wa.load(SeqCst);
    set(&editor, row, Account::CODE, 500);
    assert_eq!(wa.load(SeqCst), wakes);
    assert_eq!(b.poll(), Seen::Quiet);
    assert_eq!(b.stats(), alone.stats());
    set(&editor, row, Account::LABEL, text("three"));
    assert_eq!(b.poll(), alone.poll());
    assert_eq!(b.stats(), alone.stats());
    drop(b);
    assert_eq!(home.census().unwrap().live_subscriptions, 1);
    drop(alone);
    assert_eq!(home.census().unwrap().live_subscriptions, 0);
}

/// Registration order interleaves watches. Dispatch order is by watch,
/// then interest, even after the opener drops and both keys hit.
#[test]
fn overlapping_destinations_follow_the_proved_callback_order() {
    use super::{ByRank, OpenByCode};
    use std::sync::{Arc, Mutex};

    let World {
        editor,
        viewer,
        home,
        ..
    } = world();
    let row = insert(&editor, "one", 1);
    let shared = viewer.live_streams().unwrap();
    let pace = Pace::immediate();
    let mut opener = shared.live(OpenByCode { code: 1 }, pace).unwrap();
    let mut other = viewer.live(OpenByCode { code: 2 }, pace).unwrap();
    let mut sibling = shared.live(OpenByCode { code: 2 }, pace).unwrap();
    let mut broad = shared.live(ByRank { rank: 30 }, pace).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let record = |id| {
        let calls = calls.clone();
        move || calls.lock().unwrap().push(id)
    };
    opener.on_dirty(record(0)).unwrap();
    other.on_dirty(record(1)).unwrap();
    sibling.on_dirty(record(2)).unwrap();
    broad.on_dirty(record(3)).unwrap();
    opener.poll().unwrap();
    other.poll().unwrap();
    sibling.poll().unwrap();
    broad.poll().unwrap();
    set(&editor, row, Account::RANK, 2);
    opener.poll().unwrap();
    broad.poll().unwrap();
    set(&editor, row, Account::CODE, 2);
    drop(opener);
    other.poll().unwrap();
    sibling.poll().unwrap();
    broad.poll().unwrap();
    set(&editor, row, Account::RANK, 3);
    assert_eq!(
        *calls.lock().unwrap(),
        super::predicates::wake_vector("dispatchVector")
    );
    drop((other, sibling, broad));
    assert_eq!(home.census().unwrap().live_subscriptions, 0);
}

#[test]
fn sibling_patch_references_cannot_reveal_an_intervening_hidden_edit() {
    use super::TopAccounts;
    use worth_query_decl::Disclosed;
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::{Frame, Grant, GrantTarget, RowDelta};

    let run = |same_row: bool, edit_before_poll: Option<usize>| {
        let World {
            home,
            editor,
            viewer,
            ..
        } = world();
        let row = insert(&editor, "first", 1);
        let hidden = if same_row {
            row
        } else {
            let other = insert(&editor, "hidden", 2);
            home.govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(b"hidden"),
                    viewer.principal(),
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Entity(other.id()),
                ))
            })
            .unwrap();
            other
        };
        let open = || {
            let mut live = viewer.live(TopAccounts, Pace::immediate()).unwrap();
            let Frame::Reset(page) = live.poll().unwrap() else {
                panic!("expected initial page")
            };
            let [account] = page.rows() else {
                panic!("expected one account")
            };
            assert_eq!(account.value(Account::RANK).unwrap(), Disclosed::Present(1));
            assert_eq!(account.value(Account::RISK).unwrap(), Disclosed::Withheld);
            live
        };
        let mut twins = [(0, open()), (1, open())];
        set(&editor, row, Account::RANK, 12);
        let [a, b] = twins.each_mut().map(|(index, live)| {
            if edit_before_poll == Some(*index) {
                if same_row {
                    set(&editor, hidden, Account::RISK, 76);
                } else {
                    set(&editor, hidden, Account::RANK, 0);
                }
            }
            let Frame::Delta(changes) = live.poll().unwrap() else {
                panic!("expected delta")
            };
            let [RowDelta::Update { entity, fields }]: [_; 1] = changes.try_into().unwrap() else {
                panic!("expected a single update")
            };
            assert_eq!(entity, row.id());
            assert_eq!(fields.len(), 1);
            assert_eq!(
                fields.get(Account::RANK).unwrap(),
                Some(Disclosed::Present(12))
            );
            assert_eq!(fields.get(Account::RISK).unwrap(), None);
            fields
        });
        let aliases = std::ptr::eq(
            a.iter().next().unwrap().1.unwrap(),
            b.iter().next().unwrap().1.unwrap(),
        );
        let stats = twins.map(|(_, mut live)| {
            assert!(matches!(live.poll().unwrap(), Frame::Quiet));
            live.stats()
        });
        (aliases, stats)
    };
    for same_row in [true, false] {
        let visible_only = run(same_row, None);
        for index in [1, 0] {
            assert_eq!(
                run(same_row, Some(index)),
                visible_only,
                "same row {same_row}, before poll {index}"
            );
        }
    }
}

#[test]
fn sibling_patches_are_private_and_a_lagged_reader_diffs_its_own_page() {
    use super::TopAccounts;
    use worth_query_decl::Disclosed;
    use worth_query_host::{Frame, RowDelta};

    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "first", 1);
    let open = || {
        let mut live = viewer.live(TopAccounts, Pace::immediate()).unwrap();
        assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
        live
    };
    let mut slow = open();
    // Overflow the first window. Later subscribers already hold the new label.
    for rank in 2..265 {
        set(&editor, row, Account::RANK, rank);
    }
    set(&editor, row, Account::LABEL, text("second"));
    let (mut first, mut twin) = (open(), open());
    set(&editor, row, Account::RANK, 265);
    let patch = |frame: worth_query_host::PageFrame<Account>| {
        let Frame::Delta(mut changes) = frame else {
            panic!("expected a point update")
        };
        let Some(RowDelta::Update { entity, fields }) = changes.pop() else {
            panic!("missing patch")
        };
        assert!(changes.is_empty());
        assert_eq!(entity, row.id());
        assert_eq!(
            fields.get(Account::RANK).unwrap(),
            Some(Disclosed::Present(265))
        );
        fields
    };
    let a = patch(first.poll().unwrap());
    let b = patch(twin.poll().unwrap());
    assert_eq!((a.len(), b.len()), (1, 1));
    // Even a shared diff must expose independent references to callers.
    assert!(!std::ptr::eq(
        a.iter().next().unwrap().1.unwrap(),
        b.iter().next().unwrap().1.unwrap()
    ));
    let lagged = patch(slow.poll().unwrap());
    assert_eq!(lagged.len(), 2);
    assert_eq!(
        lagged.get(Account::LABEL).unwrap(),
        Some(Disclosed::Present(text("second")))
    );
    assert!(matches!(slow.poll().unwrap(), Frame::Quiet));
}

#[test]
fn hidden_edits_have_identical_transcripts_for_twins_across_purposes_and_revocation() {
    use super::super::fixture::SCOPE;
    use super::{shown, TopAccounts};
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
        let open = |s: &worth_query_host::Session<super::Ledger>| {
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
    use super::OpenByCode;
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
