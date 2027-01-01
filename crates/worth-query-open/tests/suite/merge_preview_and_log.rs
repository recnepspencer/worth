//! A merge preview names the rows the merge would land, disclosed to the
//! previewing principal and without landing anything; the commit log
//! pages a branch's history newest first and shows nothing to a principal
//! who may not read the branch.

use worth_query_decl::lowering::WorthRow;
use worth_query_ops::ReadHeadOpsExt;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt, OpsSessionBranchesExt, OpsSessionExt};
mod cancelled_settlement;

use worth_query_decl::{Ability, BranchProtection, EntityRef, Rights};
use worth_query_host::{ChangeKind, Grant, GrantTarget, Home, Session, MAIN};

use super::fixture::{
    editor_home, grant, principal, text, Cad, CadOp, CadOps, EditCad, Part, PartsAtX, SCOPE,
};

const MERGER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
];

/// A merger's session on `MAIN` with one part, and a feature branch the
/// merger changed: one part updated, one inserted.
fn feature() -> (Home<Cad>, Session<Cad>, Session<Cad>) {
    let (home, _) = editor_home();
    let merger = principal(&home, "merger", MERGER);
    let main = home.session(merger).unwrap();
    let kept = main
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("kept"),
            x: 1,
            y: 1,
        })
        .unwrap();
    let feature = main.branches().create("feature").unwrap();
    grant(
        &home,
        ("merger@feature", merger),
        MERGER,
        GrantTarget::Branch(feature),
    );
    let on_feature = home.session(merger).unwrap();
    on_feature.branches().switch(feature).unwrap();
    on_feature
        .act(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::SetPartX { part: kept, x: 9 },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("added"),
                        x: 2,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        })
        .unwrap();
    (home, main, on_feature)
}

#[test]
fn a_merge_preview_names_the_rows_it_would_land_without_landing_them() {
    let (home, main, on_feature) = feature();
    let feature = on_feature.current_branch().unwrap();
    let before_pin = main.pin().unwrap();
    let head = before_pin.commit();
    let branches = main.branches().list("").unwrap().len();
    let review = main
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert!(review.fast_forward());
    let landed: Vec<_> = review
        .with_candidate(|p| p.diff_from(&before_pin))
        .unwrap()
        .into_iter()
        .filter(|r| r.row == Part::ROW_NAME)
        .collect();
    let kinds: Vec<_> = landed.iter().map(|change| change.kind.clone()).collect();
    assert_eq!(kinds.len(), 2, "{landed:?}");
    assert!(kinds.contains(&ChangeKind::Inserted));
    assert!(kinds.contains(&ChangeKind::Updated {
        fields: vec![Part::X.id()]
    }));
    assert_eq!(
        main.pin().unwrap().commit(),
        head,
        "the preview landed nothing"
    );
    assert_eq!(
        main.branches().list("").unwrap().len(),
        branches,
        "the preview made no branch"
    );
    // A principal who may merge but is denied the rows previews no row.
    let blind = home
        .govern(|tx| tx.set_principal(b"blind", true))
        .unwrap()
        .0;
    let merge = &[Ability::Read, Ability::Merge];
    grant(
        &home,
        ("blind@main", blind),
        merge,
        GrantTarget::Branch(MAIN),
    );
    grant(
        &home,
        ("blind@feature", blind),
        merge,
        GrantTarget::Branch(feature),
    );
    let rows = worth_query_host::grant_named(b"blind denied rows");
    let denied = Grant::deny(
        rows,
        blind,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    );
    home.govern(|tx| tx.grant(&denied)).unwrap();
    let blind = home.session(blind).unwrap();
    let blind_before = blind.pin().unwrap();
    let review = blind
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert!(
        review
            .with_candidate(|p| p.diff_from(&blind_before))
            .unwrap()
            .is_empty(),
        "hidden rows neither appear nor count"
    );
}

#[test]
fn a_three_way_preview_of_a_target_that_forbids_branching_writes_nothing() {
    let (home, main, on_feature) = feature();
    let feature = on_feature.current_branch().unwrap();
    let protection = BranchProtection::open().forbid_branch_from();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, protection)
        .unwrap();
    let insert = |name: &str| {
        let inserted = main.observe_publication(|s| {
            s.act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text(name),
                x: 3,
                y: 3,
            })
        });
        inserted.unwrap().1.unwrap().lsn()
    };
    let lsn = insert("main only");
    let before_pin = main.pin().unwrap();
    let media = worth_query_ops::OpsHome::new(&home).media_counters();
    let review = main
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert!(!review.fast_forward() && !review.up_to_date());
    let landed: Vec<_> = review
        .with_candidate(|p| p.diff_from(&before_pin))
        .unwrap()
        .into_iter()
        .filter(|r| r.row == Part::ROW_NAME)
        .collect();
    assert_eq!(landed.len(), 2, "the update and the insert: {landed:?}");
    assert!(landed.iter().any(|row| row.kind == ChangeKind::Inserted));
    let spent = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&media);
    assert_eq!((spent.writes, spent.syncs()), (0, 0), "{spent:?}");
    assert_eq!(insert("after"), lsn + 1, "the preview took no LSN");
}

#[test]
fn a_preview_shows_each_landed_field_before_at_the_source_and_merged() {
    let (_home, main, on_feature) = feature();
    let feature = on_feature.current_branch().unwrap();
    let kept = main.pin().unwrap().query(PartsAtX { x: 1 }).unwrap().rows()[0].entity();
    let kept = EntityRef::<Part>::new(kept).unwrap();
    main.act(crate::suite::fixture::SetPartY { part: kept, y: 4 })
        .unwrap();
    let before_pin = main.pin().unwrap();
    let source_pin = on_feature.pin().unwrap();
    let review = main
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    let (diffs, edges, after_x, after_y) = review
        .with_candidate(|p| {
            Ok((
                p.diff_from(&before_pin)?,
                p.edge_diff_from(&before_pin)?,
                p.field(kept, Part::X)?,
                p.field(kept, Part::Y)?,
            ))
        })
        .unwrap();
    assert_eq!(
        before_pin.field(kept, Part::X).unwrap().present(),
        Some(1),
        "the target's own edit"
    );
    assert_eq!(
        source_pin.field(kept, Part::X).unwrap().present(),
        Some(9),
        "the source head"
    );
    assert_eq!(after_x.present(), Some(9), "both, merged");
    assert_eq!(after_y.present(), Some(4), "target's y stays");
    let kept_diff = diffs.iter().find(|r| r.entity == kept.id()).unwrap();
    assert_eq!(
        kept_diff.kind,
        ChangeKind::Updated {
            fields: vec![Part::X.id()]
        }
    );
    assert_eq!(diffs.len(), 2, "the update and the insert: {diffs:?}");
    assert!(edges.is_empty(), "no edge moved");
}

#[test]
fn an_up_to_date_preview_lands_no_rows() {
    let (_home, main, _) = feature();
    let before_pin = main.pin().unwrap();
    let review = main
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(MAIN))
        .unwrap();
    assert!(review.up_to_date());
    assert!(review
        .with_candidate(|p| p.diff_from(&before_pin))
        .unwrap()
        .is_empty());
}

#[test]
fn the_commit_log_pages_newest_first_and_hides_an_unreadable_history() {
    let (home, editor) = editor_home();
    for i in 0..5 {
        editor
            .act(EditCad {
                batch: CadOps {
                    ops: vec![
                        CadOp::SetSummary {
                            text: text(&format!("step {i}")),
                        },
                        CadOp::InsertPart {
                            scope: None,
                            name: text(&format!("p{i}")),
                            x: i,
                            y: 1,
                            cost: None,
                            notes: None,
                        },
                    ],
                },
            })
            .unwrap();
    }
    let mut summaries = Vec::new();
    let mut cursor = None;
    loop {
        let page = editor.history().commit_log(cursor, 2).unwrap();
        assert!(page.records().len() <= 2);
        summaries.extend(
            page.records()
                .iter()
                .map(|record| format!("{:?}", record.summary())),
        );
        match page.next() {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let steps: Vec<_> = summaries.iter().filter(|s| s.contains("step")).collect();
    assert_eq!(steps.len(), 5);
    assert!(
        steps[0].contains("step 4") && steps[4].contains("step 0"),
        "{steps:?}"
    );
    let stranger = home
        .govern(|tx| tx.set_principal(b"stranger", true))
        .unwrap()
        .0;
    let page = home
        .session(stranger)
        .unwrap()
        .history()
        .commit_log(None, 10)
        .unwrap();
    assert!(page.records().is_empty() && page.next().is_none());
}

#[test]
fn a_picked_counter_change_lands_once_in_the_preview_and_the_merge() {
    let (home, _) = editor_home();
    let session = home.session(principal(&home, "merger", MERGER)).unwrap();
    let _who = session.principal();
    let item = session
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("item"),
            x: 0,
            y: 0,
        })
        .unwrap();
    let branches = session.branches();
    let source = branches.create("source").unwrap();
    branches.switch(source).unwrap();
    let (_, change) = session
        .observe_publication(|session| {
            session.act(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::SetPartRevisions {
                        part: item,
                        total: 5,
                    }],
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    branches.switch(MAIN).unwrap();
    branches.cherry_pick(change.commit().unwrap()).unwrap();
    let total = || session.pin().unwrap().view(item).unwrap().revisions.total();
    assert_eq!(total(), 5);
    let before_pin = session.pin().unwrap();
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert!(preview
        .with_candidate(|p| p.diff_from(&before_pin))
        .unwrap()
        .is_empty());
    branches
        .merge_branch(source, Some(preview.digest().unwrap()), None)
        .unwrap();
    assert_eq!(total(), 5);
    let decision = session
        .pin()
        .unwrap()
        .why_merged(item, Part::REVISIONS)
        .unwrap()
        .unwrap();
    assert!(matches!(
        decision.decision,
        worth_query_ops::MergeDecision::AutoLaw(_)
    ));
}

#[test]
fn a_reverted_and_repicked_increment_agrees_in_the_disclosed_preview_and_landing() {
    use super::fixture::{config, open_on};
    use worth_query_open::{RamDisk, RamMedia};

    for recovery in ["resident", "log", "checkpoint"] {
        let disk = RamDisk::new();
        let home = open_on(RamMedia::new(&disk), config());
        let who = principal(&home, "merger", MERGER);
        let session = home.session(who).unwrap();
        let item = session
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("item"),
                x: 0,
                y: 0,
            })
            .unwrap();
        let add = |session: &Session<Cad>, amount| {
            session
                .observe_publication(|session| {
                    session.act(EditCad {
                        batch: CadOps {
                            ops: vec![CadOp::AddPartRevisions {
                                part: item,
                                delta: amount,
                            }],
                        },
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap()
                .1
                .commit()
                .unwrap()
        };
        let branches = session.branches();
        let source = branches.create("source").unwrap();
        branches.switch(source).unwrap();
        let event = add(&session, 5);
        let remaining = add(&session, 2);
        branches.switch(MAIN).unwrap();
        let picked = branches.cherry_pick(event).unwrap().commit().unwrap();
        branches.revert_commit(picked).unwrap();
        drop(session);
        let home = if recovery == "resident" {
            home
        } else {
            if recovery == "checkpoint" {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            }
            disk.crash();
            drop(home);
            open_on(RamMedia::new(&disk), config())
        };
        let session = home.session(who).unwrap();
        let branches = session.branches();
        branches.cherry_pick(event).unwrap();
        add(&session, 1);
        let total = || session.pin().unwrap().view(item).unwrap().revisions.total();
        let preview = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let after = preview
            .with_candidate(|p| Ok(p.view(item)?.revisions.total()))
            .unwrap();
        assert_eq!(after, 8);
        assert_eq!(total(), 6);
        branches
            .merge_branch(source, Some(preview.digest().unwrap()), None)
            .unwrap();
        assert_eq!(total(), 8, "{recovery}");

        // The reverted merge contributed only the remaining +2. Reapplying
        // it after that pick is still an automatic counter decision.
        let merge = session.pin().unwrap().commit();
        branches.revert_commit(merge).unwrap();
        assert_eq!(total(), 6);
        branches.cherry_pick(remaining).unwrap();
        branches.reapply_undone_merge(merge).unwrap();
        assert_eq!(total(), 8, "{recovery}");
        let decision = session
            .pin()
            .unwrap()
            .why_merged(item, Part::REVISIONS)
            .unwrap()
            .unwrap();
        assert!(matches!(
            decision.decision,
            worth_query_ops::MergeDecision::AutoLaw(_)
        ));
    }
}

#[test]
fn pinned_log_and_its_cursor_stay_on_the_reviewed_history() {
    let (_home, session) = editor_home();
    let write = |name: &str| {
        session
            .observe_publication(|session| {
                session.act(EditCad {
                    batch: CadOps {
                        ops: vec![
                            CadOp::SetSummary { text: text(name) },
                            CadOp::InsertPart {
                                scope: None,
                                name: text(name),
                                x: 1,
                                y: 1,
                                cost: None,
                                notes: None,
                            },
                        ],
                    },
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap()
            .1
            .head()
            .unwrap()
    };
    let first = write("first");
    let second = write("second");
    let shown = session.durable_shown().unwrap();
    let (review, pin) = (*shown.head().position(), shown.pin());
    assert_eq!(review, second);
    let newer = write("later");
    let page = pin.commit_log(None, 1).unwrap();
    assert_eq!(page.records()[0].commit(), second.head());
    assert_eq!(
        pin.commit_log(page.next(), 1).unwrap().records()[0].commit(),
        first.head()
    );
    assert_eq!(
        session.history().commit_log(None, 1).unwrap().records()[0].commit(),
        newer.head()
    );
    assert!(session
        .pin_at(worth_query_host::PinTarget::Commit(first.head()))
        .unwrap()
        .commit_log(Some(newer.head()), 1)
        .unwrap()
        .records()
        .is_empty());
}
