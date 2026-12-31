//! A listener sees only the publications disclosed on its chosen branch.
use std::sync::mpsc;

use worth_query_host::{CommitNotice, GrantTarget, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::super::fixture::{clock, text, HOME};
use super::program::{
    act_teller, home, member, open_account, open_hub, Bank, BankHooks, BankOp, CLERK, NORTH, TELLER,
};

#[test]
fn three_publications_on_two_branches_keep_their_heads_and_order() {
    let home = home();
    let writer = member(&home, "writer", TELLER);
    let fork = writer.branches().create("review").unwrap();
    let (send, received) = mpsc::channel();
    let record = move |notice| send.send(notice).unwrap();
    let main = writer.on_commit(record.clone()).unwrap();
    writer.branches().switch(fork).unwrap();
    let _review = writer.on_commit(record).unwrap();
    let expected = [MAIN, fork, MAIN].map(|branch| {
        writer.branches().switch(branch).unwrap();
        open_hub(&writer);
        CommitNotice {
            branch,
            head: writer.pin().unwrap().commit(),
        }
    });
    drop(main);
    open_hub(&writer);
    assert_eq!(received.try_iter().collect::<Vec<_>>(), expected);
}

#[test]
fn hidden_fields_and_a_branch_without_entry_leave_identical_callback_traces() {
    let world = |hidden: bool| {
        let (send, received) = mpsc::channel();
        let home = home();
        let writer = member(&home, "writer", TELLER);
        let clerk = member(&home, "clerk", CLERK);
        let account = open_account(&writer, NORTH, open_hub(&writer), "one").account;
        let _watch = clerk.on_commit(move |n| send.send(n).unwrap()).unwrap();
        act_teller(&writer, [BankOp::AddAccountBalance { account, delta: 1 }]).unwrap();
        let visible = writer.pin().unwrap().commit();
        if hidden {
            act_teller(
                &writer,
                [BankOp::SetAccountTaxId {
                    account,
                    tax_id: text("private"),
                }],
            )
            .unwrap();
        }
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Branch(MAIN),
                worth_query_host::grant_named(b"clerk@main"),
            )
        })
        .unwrap();
        assert!(clerk.pin().is_err());
        if hidden {
            // Row rights remain. Only the branch entry check prevents release.
            act_teller(&writer, [BankOp::AddAccountBalance { account, delta: 2 }]).unwrap();
        }
        let trace = received.try_iter().collect::<Vec<_>>();
        assert_eq!(
            trace,
            [CommitNotice {
                branch: MAIN,
                head: visible
            }]
        );
        trace
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn cold_reopen_delivers_only_new_publications() {
    let (send, received) = mpsc::channel();
    let disk = RamDisk::new();
    let open = || {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
            RamMedia::new(&disk),
            config,
        ))
        .provide(BankHooks::default())
        .open()
        .unwrap()
        .0
    };
    let home = open();
    let writer = member(&home, "writer", TELLER);
    let who = writer.principal();
    open_hub(&writer);
    let old = writer.pin().unwrap().commit();
    drop(writer);
    home.close().unwrap();
    drop(home);
    let home = open();
    let writer = home.session(who).unwrap();
    let _watch = writer.on_commit(move |n| send.send(n).unwrap()).unwrap();
    assert_eq!(writer.pin().unwrap().commit(), old);
    open_hub(&writer);
    let head = writer.pin().unwrap().commit();
    assert_ne!(old, head);
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [CommitNotice { branch: MAIN, head }]
    );
}

#[test]
fn a_callback_that_publishes_twice_does_not_collapse_intermediate_heads() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = home();
    let writer = member(&home, "writer", TELLER);
    let listener = home.session(writer.principal()).unwrap();
    let (send, notices) = mpsc::channel();
    let (record, heads) = mpsc::channel();
    let first = AtomicBool::new(true);
    let _watch = listener
        .on_commit(move |notice| {
            send.send(notice.head).unwrap();
            if first.swap(false, Ordering::SeqCst) {
                record.send(writer.pin().unwrap().commit()).unwrap();
                for _ in 0..2 {
                    open_hub(&writer);
                    record.send(writer.pin().unwrap().commit()).unwrap();
                }
            }
        })
        .unwrap();
    open_hub(&listener);
    let expected = heads.try_iter().collect::<Vec<_>>();
    assert_eq!(expected.len(), 3);
    assert_eq!(notices.try_iter().collect::<Vec<_>>(), expected);
}

#[test]
fn revoking_row_access_in_a_callback_withholds_the_rest_of_its_batch() {
    use super::program::HUB;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let home = home();
    let writer = member(&home, "writer", TELLER);
    let clerk = member(&home, "clerk", CLERK);
    let nested = home.session(writer.principal()).unwrap();
    let (send, notices) = mpsc::channel();
    let calls = AtomicUsize::new(0);
    let _watch = clerk
        .on_commit(move |notice| {
            send.send(notice).unwrap();
            match calls.fetch_add(1, Ordering::SeqCst) {
                0 => {
                    open_hub(&nested);
                    open_hub(&nested);
                }
                1 => {
                    let id =
                        worth_query_host::grant_named(format!("clerk@{}", HUB.get()).as_bytes());
                    home.govern(|tx| tx.revoke(GrantTarget::Scope(HUB), id))
                        .unwrap();
                }
                _ => {}
            }
        })
        .unwrap();
    open_hub(&writer);
    assert!(clerk.pin().is_ok(), "entry alone still stands");
    assert_eq!(notices.try_iter().count(), 2);
}

#[test]
fn a_visible_child_insert_reports_its_publication_head() {
    let home = home();
    let writer = member(&home, "writer", TELLER);
    let account = open_account(&writer, NORTH, open_hub(&writer), "one").account;
    let reader = super::sub_accounts::reader_of(&home, "reader", account);
    let (send, notices) = mpsc::channel();
    let _watch = reader.on_commit(move |n| send.send(n).unwrap()).unwrap();
    super::owner_sides::child(&writer, account);
    let head = writer.pin().unwrap().commit();
    assert_eq!(
        notices.try_iter().collect::<Vec<_>>(),
        [CommitNotice { branch: MAIN, head }]
    );
}

#[test]
fn a_hidden_refile_preserves_every_pending_visible_head() {
    use super::super::fixture::{Drive, DriveEdit, DriveOp, DriveOps};
    use super::super::posture_isolation::{drive, refile};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use worth_query_host::{Acted, Run, Session};

    let world = |move_hidden: bool| {
        let (home, editor, reader, (_, second, visible)) = drive();
        let (seeded, _) = editor
            .act(Run::fresh(DriveEdit {
                batch: DriveOps {
                    ops: vec![
                        DriveOp::InsertFolder {
                            scope: None,
                            label: text("third"),
                        },
                        DriveOp::InsertFiledDoc {
                            scope: None,
                            folder: second,
                            size: 1,
                        },
                    ],
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
        let (third, hidden) = (seeded.folders[0], seeded.docs[0]);
        let write = move |session: &Session<Drive>, size| {
            session
                .act(Run::fresh(crate::suite::fixture::SetDocSize {
                    doc: visible,
                    size,
                }))
                .and_then(Acted::executed)
                .unwrap();
        };
        let nested = home.session(editor.principal()).unwrap();
        let (send, notices) = mpsc::channel();
        let (record, heads) = mpsc::channel();
        let calls = AtomicUsize::new(0);
        let _watch = reader
            .on_commit(move |notice| {
                send.send(notice).unwrap();
                match calls.fetch_add(1, Ordering::SeqCst) {
                    0 => {
                        record.send(nested.pin().unwrap().commit()).unwrap();
                        for size in [9, 10] {
                            write(&nested, size);
                            record.send(nested.pin().unwrap().commit()).unwrap();
                        }
                    }
                    1 if move_hidden => refile(&nested, hidden, (second, third)),
                    _ => {}
                }
            })
            .unwrap();
        write(&editor, 8);
        let expected = heads
            .try_iter()
            .map(|head| CommitNotice { branch: MAIN, head })
            .collect::<Vec<_>>();
        assert_eq!(expected.len(), 3);
        (notices.try_iter().collect::<Vec<_>>(), expected)
    };
    let (baseline, expected) = world(false);
    assert_eq!(baseline, expected);
    let (with_refile, expected) = world(true);
    assert_eq!(with_refile, baseline);
    assert_eq!(with_refile, expected);
}

#[test]
fn deleting_a_visible_child_alone_or_with_its_parent_reports_the_exact_head() {
    for cascade in [false, true] {
        let home = home();
        let writer = member(&home, "writer", TELLER);
        let account = open_account(&writer, NORTH, open_hub(&writer), "one").account;
        let child = super::owner_sides::child(&writer, account);
        let reader = super::sub_accounts::reader_of(&home, "reader", account);
        let (send, notices) = mpsc::channel();
        let _watch = reader.on_commit(move |n| send.send(n).unwrap()).unwrap();
        act_teller(
            &writer,
            [if cascade {
                BankOp::DeleteAccount { account }
            } else {
                BankOp::DeleteSubAccount { sub: child }
            }],
        )
        .unwrap();
        let pin = writer.pin().unwrap();
        assert!(!pin.exists(child).unwrap());
        assert_eq!(pin.exists(account).unwrap(), !cascade);
        assert_eq!(
            notices.try_iter().collect::<Vec<_>>(),
            [CommitNotice {
                branch: MAIN,
                head: pin.commit()
            }]
        );
    }
}

#[test]
fn deleting_a_hidden_child_is_silent() {
    let world = |with_child: bool| {
        let home = home();
        let writer = member(&home, "writer", TELLER);
        let hub = open_hub(&writer);
        let account = open_account(&writer, NORTH, hub, "one").account;
        let other = open_account(&writer, NORTH, hub, "two").account;
        let reader = super::sub_accounts::reader_of(&home, "reader", account);
        let child = with_child.then(|| super::owner_sides::child(&writer, other));
        let (send, notices) = mpsc::channel();
        let _watch = reader.on_commit(move |n| send.send(n).unwrap()).unwrap();
        if let Some(child) = child {
            assert!(!reader.pin().unwrap().exists(child).unwrap());
            act_teller(&writer, [BankOp::DeleteSubAccount { sub: child }]).unwrap();
        }
        notices.try_iter().collect::<Vec<_>>()
    };
    let baseline = world(false);
    assert!(baseline.is_empty());
    assert_eq!(world(true), baseline);
}

#[test]
fn a_visible_child_deletion_preserves_all_pending_heads_in_order() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let home = home();
    let writer = member(&home, "writer", TELLER);
    let account = open_account(&writer, NORTH, open_hub(&writer), "one").account;
    let child = super::owner_sides::child(&writer, account);
    let reader = super::sub_accounts::reader_of(&home, "reader", account);
    let nested = home.session(writer.principal()).unwrap();
    let (send, notices) = mpsc::channel();
    let (record, heads) = mpsc::channel();
    let calls = AtomicUsize::new(0);
    let _watch = reader
        .on_commit(move |notice| {
            send.send(notice).unwrap();
            let capture = || record.send(nested.pin().unwrap().commit()).unwrap();
            match calls.fetch_add(1, Ordering::SeqCst) {
                0 => {
                    capture();
                    for _ in 0..2 {
                        act_teller(&nested, [BankOp::AddAccountBalance { account, delta: 1 }])
                            .unwrap();
                        capture();
                    }
                }
                1 => {
                    act_teller(&nested, [BankOp::DeleteSubAccount { sub: child }]).unwrap();
                    capture();
                }
                _ => {}
            }
        })
        .unwrap();
    act_teller(&writer, [BankOp::AddAccountBalance { account, delta: 1 }]).unwrap();
    let expected = heads
        .try_iter()
        .map(|head| CommitNotice { branch: MAIN, head })
        .collect::<Vec<_>>();
    assert_eq!(expected.len(), 4);
    assert_eq!(notices.try_iter().collect::<Vec<_>>(), expected);
}

#[test]
fn refiling_reports_the_head_only_when_the_document_remains_readable() {
    use super::super::fixture::grant;
    use super::super::posture_isolation::{drive, refile};
    use worth_query_decl::Ability;
    for readable in [false, true] {
        let (home, editor, reader, (first, second, doc)) = drive();
        if readable {
            grant(
                &home,
                ("reader second", reader.principal()),
                &[Ability::Read],
                GrantTarget::Entity(second.id()),
            );
        }
        let (send, notices) = mpsc::channel();
        let _watch = reader.on_commit(move |n| send.send(n).unwrap()).unwrap();
        assert!(reader.pin().unwrap().exists(doc).unwrap());
        refile(&editor, doc, (first, second));
        assert_eq!(reader.pin().unwrap().exists(doc).unwrap(), readable);
        let expected = readable.then(|| CommitNotice {
            branch: MAIN,
            head: editor.pin().unwrap().commit(),
        });
        assert_eq!(
            notices.try_iter().collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
    }
}

#[test]
fn refiling_into_a_readable_folder_reports_the_arrival_head() {
    use super::super::posture_isolation::{drive, refile};
    let (_home, editor, reader, (first, second, doc)) = drive();
    refile(&editor, doc, (first, second));
    assert!(!reader.pin().unwrap().exists(doc).unwrap());
    let (send, notices) = mpsc::channel();
    let _watch = reader.on_commit(move |n| send.send(n).unwrap()).unwrap();
    refile(&editor, doc, (second, first));
    assert!(reader.pin().unwrap().exists(doc).unwrap());
    assert_eq!(
        notices.try_iter().collect::<Vec<_>>(),
        [CommitNotice {
            branch: MAIN,
            head: editor.pin().unwrap().commit(),
        }]
    );
}
