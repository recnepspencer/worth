//! A merge candidate or previewed action answers a producer from the
//! reader's committed memo while its changes leave every dependency
//! alone. What they touch is computed on the candidate. No answer is
//! written back until a landing reads it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use worth_query_host::SnapshotRead;

use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{
    Acted, BranchId, Error, Grant, GrantTarget, Home, PinnedSnapshot, Run, Session, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{
    config, count_parts, counting_home, drive_home, grant, principal, seen_size, text, Cad, CadOp,
    CadOps, CadResult, Count, Drive, DriveEdit, DriveOp, DriveOps, EditCad, Part, PartCount,
    SeenSize, EDITOR, OWNER,
};
use super::one_job::{AskOnce, SaveOnce};

mod authority_moves;
mod release_fence;

type Id = EntityRef<Part>;

const GONE: u64 = u64::MAX;
const TABLE: usize = usize::MAX;

fn edit(session: &Session<Cad>, branch: BranchId, ops: Vec<CadOp>) -> CadResult {
    session.branches().switch(branch).unwrap();
    let (answer, _) = session
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .unwrap();
    session.branches().switch(MAIN).unwrap();
    answer
}

/// Which questions ran, in the order they did: each part's place in the
/// workspace, or [`TABLE`] for one about the table.
struct Ran {
    log: Arc<Mutex<Vec<Option<Id>>>>,
    parts: Vec<Id>,
}

/// A merger on main beside a `feature` branch, with six parts: part `i`
/// lies at `x == i`. A part's `x` is [`GONE`] once it is deleted.
fn workspace() -> (Home<Cad>, Session<Cad>, BranchId, Ran) {
    let log = Arc::new(Mutex::<Vec<_>>::default());
    let runs = log.clone();
    let media = RamMedia::new(&RamDisk::new());
    let home = counting_home(media, config(), move |reads, asked| {
        let of = match asked.count {
            Count::X(id) => Some(id),
            Count::Page
            | Count::All
            | Count::First
            | Count::AtX(_)
            | Count::Costly
            | Count::Cost(_)
            | Count::Exists(_)
            | Count::SumX(_)
            | Count::Slots(..)
            | Count::Constant(_)
            | Count::Sum(_)
            | Count::Below(..) => None,
        };
        runs.lock().unwrap().push(of);
        match of {
            Some(id) if !reads.exists(id)? => Ok(GONE),
            _ => count_parts(reads, asked),
        }
    });
    principal(&home, "editor", EDITOR);
    let who = principal(&home, "merger", OWNER);
    let merger = home.session(who).unwrap();
    let parts = edit(
        &merger,
        MAIN,
        (0..6)
            .map(|i| CadOp::InsertPart {
                scope: None,
                name: text(&format!("p{i}")),
                x: i,
                y: 0,
                cost: None,
                notes: None,
            })
            .collect(),
    )
    .parts;
    let feature = merger.branches().create("feature").unwrap();
    (home, merger, feature, Ran { log, parts })
}

/// Where each of `parts` lies, as `read` answers.
fn positions(
    parts: &[Id],
    read: impl FnMut(Count) -> Result<u64, Error>,
) -> Result<Vec<u64>, Error> {
    parts.iter().copied().map(Count::X).map(read).collect()
}

impl Ran {
    fn positions(&self, read: impl FnMut(Count) -> Result<u64, Error>) -> Result<Vec<u64>, Error> {
        positions(&self.parts, read)
    }

    fn persist(&self, home: &Home<Cad>, pin: &PinnedSnapshot<Cad>) -> Vec<u64> {
        self.positions(|x| home.save::<PartCount>(pin, x)).unwrap()
    }

    fn take(&self) -> Vec<usize> {
        let place = |id| self.parts.iter().position(|part| *part == id).unwrap();
        let ran = std::mem::take(&mut *self.log.lock().unwrap());
        ran.into_iter().map(|of| of.map_or(TABLE, place)).collect()
    }
}

#[test]
fn a_busy_home_reuses_untouched_memos_through_a_preview_and_lands_the_merge() {
    let (home, merger, feature, ran) = workspace();
    edit(
        &merger,
        feature,
        vec![CadOp::SetPartX {
            part: ran.parts[0],
            x: 90,
        }],
    );
    ran.persist(&home, &merger.pin().unwrap());
    // Every memo is now of an earlier commit, and part 5's is stale.
    edit(
        &merger,
        MAIN,
        vec![CadOp::SetPartX {
            part: ran.parts[5],
            x: 50,
        }],
    );
    ran.take();

    let head = merger.pin().unwrap().commit();
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let review = merger
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    let seen = review
        .with_candidate(|candidate| {
            let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
            let first = ran.positions(|x| candidate.once::<PartCount>(x))?;
            assert_eq!(ran.take(), [0, 5], "only what moved since its memo");
            assert_eq!(worth_query_ops::OpsHome::new(&home).memo_stats()?, stats);
            let after = worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .reading_stats();
            assert_eq!(
                (after.marked, after.admitted, after.nodes),
                (before.marked, before.admitted, before.nodes)
            );
            assert_eq!(
                worth_query_ops::OpsHome::new(&home).media_counters().writes,
                writes
            );
            // Another reader warms the same home meanwhile.
            let warmed = std::thread::scope(|scope| {
                let (home, ran, who) = (&home, &ran, merger.principal());
                scope
                    .spawn(move || {
                        let pin = home.session(who).unwrap().pin().unwrap();
                        (ran.persist(home, &pin), ran.take())
                    })
                    .join()
                    .unwrap()
            });
            assert_eq!(warmed, (vec![0, 1, 2, 3, 4, 50], vec![5]));
            assert!(
                worth_query_ops::OpsHome::new(&home).media_counters().writes > writes,
                "the memo landed"
            );
            let again = ran.positions(|x| candidate.once::<PartCount>(x))?;
            assert!(
                ran.take().is_empty(),
                "the candidate kept both cold answers"
            );
            assert_eq!(again, first);
            Ok(first)
        })
        .unwrap();
    assert_eq!(seen, [90, 1, 2, 3, 4, 50]);

    // The candidate's own answer reached no committed memo.
    let pin = merger.pin().unwrap();
    assert_eq!(pin.commit(), head);
    assert_eq!(ran.persist(&home, &pin), [0, 1, 2, 3, 4, 50]);
    assert_eq!(ran.take(), Vec::<usize>::new());
    let branches = merger.branches();
    branches.merge_branch(feature, None, None).unwrap();
    let landed = merger.pin().unwrap();
    assert_eq!(ran.persist(&home, &landed), seen);
    assert_eq!(ran.take(), Vec::<usize>::new(), "the preview computed it");
}

#[test]
fn a_candidate_recomputes_every_reading_its_changes_reach() {
    let (home, merger, feature, ran) = workspace();
    // These memos are of the very commit id a candidate carries.
    let pin = merger.pin().unwrap();
    ran.persist(&home, &pin);
    let count = home.save::<PartCount>(&pin, Count::All);
    assert_eq!(count.unwrap(), 6);
    ran.take();
    let preview = || {
        let review = merger
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(feature))
            .unwrap();
        let seen = review.with_candidate(|candidate| {
            let rows = ran.positions(|x| candidate.once::<PartCount>(x))?;
            let count = candidate.once::<PartCount>(Count::All)?;
            Ok((rows, count))
        });
        (seen.unwrap(), ran.take())
    };
    assert_eq!(preview(), ((vec![0, 1, 2, 3, 4, 5], 6), vec![]));
    edit(
        &merger,
        feature,
        vec![
            CadOp::SetPartX {
                part: ran.parts[1],
                x: 10,
            },
            CadOp::DeletePart { part: ran.parts[2] },
            CadOp::InsertPart {
                scope: None,
                name: text("p6"),
                x: 6,
                y: 0,
                cost: None,
                notes: None,
            },
            CadOp::InsertPart {
                scope: None,
                name: text("p7"),
                x: 7,
                y: 0,
                cost: None,
                notes: None,
            },
        ],
    );
    assert_eq!(
        preview(),
        ((vec![0, 10, GONE, 3, 4, 5], 7), vec![1, 2, TABLE])
    );
}

#[test]
fn a_candidate_reruns_a_predicate_only_when_a_merged_row_enters_or_leaves_it() {
    let (home, merger, feature, ran) = workspace();
    let pin = merger.pin().unwrap();
    let saved = home.save::<PartCount>(&pin, Count::AtX(3));
    assert_eq!((saved.unwrap(), ran.take().len()), (1, 1));
    for (moved, to, seen) in [(0, 9, (1, 0)), (1, 3, (2, 1)), (3, 8, (1, 1))] {
        edit(
            &merger,
            feature,
            vec![CadOp::SetPartX {
                part: ran.parts[moved],
                x: to,
            }],
        );
        let review = merger
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(feature))
            .unwrap();
        let count = review.with_candidate(|c| c.once::<PartCount>(Count::AtX(3)));
        assert_eq!(
            (count.unwrap(), ran.take().len()),
            seen,
            "part {moved} to {to}"
        );
    }
}

#[test]
fn a_previewed_action_reuses_the_memos_its_write_leaves_valid() {
    let (home, merger, _, ran) = workspace();
    ran.persist(&home, &merger.pin().unwrap());
    ran.take();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let seen = merger.preview(
        worth_query_host::Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::SetPartX {
                    part: ran.parts[3],
                    x: 33,
                }],
            },
        }),
        |_, settled| ran.positions(|x| settled.once::<PartCount>(x)),
    );
    assert_eq!(seen.unwrap(), [0, 1, 2, 33, 4, 5]);
    assert_eq!(ran.take(), [3]);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).memo_stats().unwrap(),
        stats
    );
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(
        (after.marked, after.admitted, after.nodes),
        (before.marked, before.admitted, before.nodes)
    );
}

#[test]
fn another_principals_memo_neither_answers_nor_changes_what_a_previewer_sees() {
    let observe = |warmed: bool| {
        let (home, merger, feature, ran) = workspace();
        edit(
            &merger,
            feature,
            vec![CadOp::SetPartX {
                part: ran.parts[0],
                x: 90,
            }],
        );
        if warmed {
            ran.persist(&home, &merger.pin().unwrap());
            ran.take();
        }
        let supplier = principal(&home, "supplier", OWNER);
        let on_feature = ("supplier@feature", supplier);
        grant(&home, on_feature, OWNER, GrantTarget::Branch(feature));
        let withheld = Grant::deny(
            worth_query_host::grant_named(b"withheld part"),
            supplier,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(ran.parts[1].id()),
        );
        home.govern(|tx| tx.grant(&withheld)).unwrap();
        let supplier = home.session(supplier).unwrap();
        let review = supplier
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(feature))
            .unwrap();
        let seen =
            review.with_candidate(|candidate| ran.positions(|x| candidate.once::<PartCount>(x)));
        (seen.unwrap(), ran.take())
    };
    let cold = observe(false);
    assert_eq!(
        cold,
        (vec![90, GONE, 2, 3, 4, 5], vec![0, 1, 2, 3, 4, 5]),
        "the denied part is absent and every producer runs"
    );
    assert_eq!(observe(true), cold);
}

/// A drive, and how often it sized a document.
fn counted_drive() -> (Arc<AtomicUsize>, Home<Drive>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let ran = runs.clone();
    let home = drive_home(move |c, doc| {
        ran.fetch_add(1, Ordering::Relaxed);
        seen_size(c, doc)
    });
    (runs, home)
}

#[test]
fn a_candidate_that_refiles_a_row_out_of_reach_answers_from_no_memo() {
    let (runs, home) = counted_drive();
    let (home, editor, reader, (first, second, doc)) = super::posture_isolation::drive_in(home);
    let merge = &[Ability::Merge];
    let main = GrantTarget::Branch(MAIN);
    grant(&home, ("reader merges", reader.principal()), merge, main);
    let source = |name, refiled: bool| {
        let source = editor.branches().create(name).unwrap();
        let target = GrantTarget::Branch(source);
        grant(&home, (name, reader.principal()), merge, target);
        editor.branches().switch(source).unwrap();
        let mut ops = Vec::new();
        if refiled {
            ops.push(DriveOp::RefileDoc {
                doc,
                from: first,
                to: second,
            });
        }
        ops.push(DriveOp::InsertDoc {
            scope: None,
            size: 1,
        });
        editor
            .act(Run::fresh(DriveEdit {
                batch: DriveOps { ops },
            }))
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        source
    };
    let (kept, refiled) = (source("kept", false), source("refiled", true));
    let taken = || runs.swap(0, Ordering::Relaxed);
    let pin = reader.pin().unwrap();
    let saved = home.save::<SeenSize>(&pin, doc);
    assert_eq!((saved.unwrap(), taken()), (7, 1));
    let preview = |source| {
        let review = reader.branches().review(source).unwrap();
        let seen = review.with_candidate(|candidate| candidate.once::<SeenSize>(doc));
        (seen.unwrap(), taken())
    };
    assert_eq!(preview(worth_query_host::ReviewTarget::Merge(kept)), (7, 0));
    assert_eq!(
        preview(worth_query_host::ReviewTarget::Merge(refiled)),
        (-1, 1),
        "the merge hides the doc"
    );
}

#[test]
fn preview_reuses_an_older_variant_without_changing_branch_state() {
    let (home, merger, _, ran) = workspace();
    let read = || positions(&ran.parts[..1], |x| merger.pin()?.once::<PartCount>(x)).unwrap();
    assert_eq!(read(), [0]);
    edit(
        &merger,
        MAIN,
        vec![CadOp::SetPartX {
            part: ran.parts[0],
            x: 7,
        }],
    );
    assert_eq!(read(), [7]);
    assert_eq!(ran.take(), [0, 0]);
    let before = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    let seen = merger
        .preview(
            worth_query_host::Run::fresh(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::SetPartX {
                        part: ran.parts[0],
                        x: 0,
                    }],
                },
            }),
            |_, pin| positions(&ran.parts[..1], |x| pin.once::<PartCount>(x)),
        )
        .unwrap();
    assert_eq!(seen, [0]);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).memo_stats().unwrap(),
        before
    );
    assert_eq!(read(), [7]);
    assert!(ran.take().is_empty());
}

#[test]
fn one_staged_diff_serves_all_readings_of_the_same_basis() {
    let (home, merger, _, ran) = workspace();
    ran.persist(&home, &merger.pin().unwrap());
    ran.take();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let seen = merger
        .preview(
            worth_query_host::Run::fresh(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::SetPartX {
                        part: ran.parts[3],
                        x: 33,
                    }],
                },
            }),
            |_, pin| ran.positions(|x| pin.once::<PartCount>(x)),
        )
        .unwrap();
    assert_eq!(seen, [0, 1, 2, 33, 4, 5]);
    assert_eq!(ran.take(), [3]);
    let diffs = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats()
        .preview_diffs
        - before.preview_diffs;
    assert_eq!(diffs, 1);
}

#[test]
fn repeated_cold_demands_in_one_inspection_execute_once() {
    let (_, merger, _, ran) = workspace();
    merger
        .preview(
            worth_query_host::Run::fresh(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::SetPartX {
                        part: ran.parts[0],
                        x: 42,
                    }],
                },
            }),
            |_, pin| {
                for _ in 0..8 {
                    let seen = positions(&ran.parts[..1], |x| pin.once::<PartCount>(x))?;
                    assert_eq!(seen, [42]);
                }
                Ok(())
            },
        )
        .unwrap();
    let calls = ran.take();
    assert_eq!(calls, [0]);
}
