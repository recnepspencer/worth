//! A merge candidate or previewed action answers a producer from the
//! reader's committed memo while its changes leave every dependency
//! alone. What they touch is computed on the candidate. No answer is
//! written back until a landing reads it.

use std::cell::{Cell, RefCell};

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BranchId, Confined, Draft, Error, Grant, GrantTarget, Home, PinnedSnapshot,
    Reading, Rights, Run, Session, SnapshotRead, MAIN,
};

use super::fixture::{
    editor_home, grant, part, principal, Cad, Doc, Drive, DriveEdit, Edit, FiledIn, Part,
    PartCount, PartsAtX, PartsByName, SeenSize, OWNER,
};

mod authority_moves;
mod release_fence;

type Id = EntityRef<Part>;

const GONE: u64 = u64::MAX;
const TABLE: usize = usize::MAX;

fn edit<R>(
    session: &Session<Cad>,
    branch: BranchId,
    write: impl FnMut(&mut Draft<'_, Cad, Edit>) -> Result<R, Error>,
) -> R {
    session.branches().switch(branch).unwrap();
    let (answer, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed)
        .unwrap();
    session.branches().switch(MAIN).unwrap();
    answer
}

/// A merger on main beside a `feature` branch, with six parts: part `i`
/// lies at `x == i`.
fn workspace() -> (Home<Cad>, Session<Cad>, BranchId, Vec<Id>) {
    let (home, _) = editor_home();
    let who = principal(&home, "merger", OWNER);
    let merger = home.session(who).unwrap();
    let parts = edit(&merger, MAIN, |w| {
        (0..6)
            .map(|i| w.insert(part(&format!("p{i}"), i, 0)))
            .collect::<Result<Vec<_>, _>>()
    });
    let feature = merger.branches().create("feature").unwrap();
    (home, merger, feature, parts)
}

/// Which producers ran, in the order they did.
#[derive(Default)]
struct Ran(RefCell<Vec<usize>>);

impl Ran {
    /// One reading per part of its `x`, or [`GONE`] once it is deleted.
    fn positions(
        &self,
        parts: &[Id],
        mut read: impl FnMut(
            Reading<'_>,
            &dyn Fn(&Confined<'_, Cad>) -> Result<u64, Error>,
        ) -> Result<u64, Error>,
    ) -> Result<Vec<u64>, Error> {
        (parts.iter().enumerate())
            .map(|(i, &id)| {
                read(Reading::for_rows(b"position", &[id.id()]), &|reads| {
                    self.0.borrow_mut().push(i);
                    match reads.exists(id)? {
                        true => Ok(reads.view(id)?.x as u64),
                        false => Ok(GONE),
                    }
                })
            })
            .collect()
    }

    fn count(&self, reads: &Confined<'_, Cad>) -> Result<u64, Error> {
        self.0.borrow_mut().push(TABLE);
        Ok(reads.query_all(PartsByName)?.len() as u64)
    }

    fn persist(&self, home: &Home<Cad>, pin: &PinnedSnapshot<Cad>, parts: &[Id]) -> Vec<u64> {
        self.positions(parts, |reading, x| {
            home.produce_persisted::<PartCount>(pin, reading, x)
        })
        .unwrap()
    }

    fn take(&self) -> Vec<usize> {
        self.0.take()
    }
}

#[test]
fn a_busy_home_reuses_untouched_memos_through_a_preview_and_lands_the_merge() {
    let (home, merger, feature, parts) = workspace();
    edit(&merger, feature, |w| w.set(parts[0], Part::X, 90));
    let ran = Ran::default();
    ran.persist(&home, &merger.pin().unwrap(), &parts);
    // Every memo is now of an earlier commit, and part 5's is stale.
    edit(&merger, MAIN, |w| w.set(parts[5], Part::X, 50));
    ran.take();

    let head = merger.pin().unwrap().commit();
    let stats = home.memo_stats().unwrap();
    let before = home.diagnostics().reading_stats();
    let review = merger.branches().preview_merge(feature, None).unwrap();
    let seen = review
        .with_candidate(&review.resolutions(), |candidate| {
            let writes = home.media_counters().writes;
            let first = ran.positions(&parts, |r, x| candidate.produce::<PartCount>(r, x))?;
            assert_eq!(ran.take(), [0, 5], "only what moved since its memo");
            assert_eq!(home.memo_stats()?, stats);
            let after = home.diagnostics().reading_stats();
            assert_eq!(
                (after.marked, after.admitted, after.nodes),
                (before.marked, before.admitted, before.nodes)
            );
            assert_eq!(home.media_counters().writes, writes);
            // Another reader warms the same home meanwhile.
            let warmed = std::thread::scope(|scope| {
                let (home, parts, who) = (&home, &parts, merger.principal());
                scope
                    .spawn(move || {
                        let ran = Ran::default();
                        let pin = home.session(who).unwrap().pin().unwrap();
                        (ran.persist(home, &pin, parts), ran.take())
                    })
                    .join()
                    .unwrap()
            });
            assert_eq!(warmed, (vec![0, 1, 2, 3, 4, 50], vec![5]));
            assert!(home.media_counters().writes > writes, "the memo landed");
            let again = ran.positions(&parts, |r, x| candidate.produce::<PartCount>(r, x))?;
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
    assert_eq!(ran.persist(&home, &pin, &parts), [0, 1, 2, 3, 4, 50]);
    assert_eq!(ran.take(), Vec::<usize>::new());
    let branches = merger.branches();
    branches.merge_branch(feature, None, None, None).unwrap();
    let landed = merger.pin().unwrap();
    assert_eq!(ran.persist(&home, &landed, &parts), seen);
    assert_eq!(ran.take(), Vec::<usize>::new(), "the preview computed it");
}

#[test]
fn a_candidate_recomputes_every_reading_its_changes_reach() {
    let (home, merger, feature, parts) = workspace();
    let ran = Ran::default();
    let table = Reading::whole_tables(b"count");
    // These memos are of the very commit id a candidate carries.
    let pin = merger.pin().unwrap();
    ran.persist(&home, &pin, &parts);
    let count = home.produce_persisted::<PartCount>(&pin, table, |r| ran.count(r));
    assert_eq!(count.unwrap(), 6);
    ran.take();
    let preview = || {
        let review = merger.branches().preview_merge(feature, None).unwrap();
        let seen = review.with_candidate(&review.resolutions(), |candidate| {
            let rows = ran.positions(&parts, |r, x| candidate.produce::<PartCount>(r, x))?;
            let count = candidate.produce::<PartCount>(table, |r| ran.count(r))?;
            Ok((rows, count))
        });
        (seen.unwrap(), ran.take())
    };
    assert_eq!(preview(), ((vec![0, 1, 2, 3, 4, 5], 6), vec![]));
    edit(&merger, feature, |w| {
        w.set(parts[1], Part::X, 10)?;
        w.delete(parts[2])?;
        w.insert(part("p6", 6, 0))?;
        w.insert(part("p7", 7, 0))
    });
    assert_eq!(
        preview(),
        ((vec![0, 10, GONE, 3, 4, 5], 7), vec![1, 2, TABLE])
    );
}

#[test]
fn a_candidate_reruns_a_predicate_only_when_a_merged_row_enters_or_leaves_it() {
    let (home, merger, feature, parts) = workspace();
    let runs = Cell::new(0);
    let reading = Reading::for_rows(b"at three", &[]).with_queries();
    let at_three = |reads: &Confined<'_, Cad>| {
        runs.set(runs.get() + 1);
        Ok(reads.query_all(PartsAtX { x: 3 })?.len() as u64)
    };
    let pin = merger.pin().unwrap();
    let saved = home.produce_persisted::<PartCount>(&pin, reading, at_three);
    assert_eq!((saved.unwrap(), runs.take()), (1, 1));
    for (moved, to, seen) in [(0, 9, (1, 0)), (1, 3, (2, 1)), (3, 8, (1, 1))] {
        edit(&merger, feature, |w| w.set(parts[moved], Part::X, to));
        let review = merger.branches().preview_merge(feature, None).unwrap();
        let count = review.with_candidate(&review.resolutions(), |candidate| {
            candidate.produce::<PartCount>(reading, at_three)
        });
        assert_eq!((count.unwrap(), runs.take()), seen, "part {moved} to {to}");
    }
}

#[test]
fn a_previewed_action_reuses_the_memos_its_write_leaves_valid() {
    let (home, merger, _, parts) = workspace();
    let ran = Ran::default();
    ran.persist(&home, &merger.pin().unwrap(), &parts);
    ran.take();
    let writes = home.media_counters().writes;
    let stats = home.memo_stats().unwrap();
    let before = home.diagnostics().reading_stats();
    let seen = merger.preview_act::<Edit, _, _>(
        merger.principal(),
        None,
        |w| w.set(parts[3], Part::X, 33),
        |_, settled| ran.positions(&parts, |r, x| settled.produce::<PartCount>(r, x)),
    );
    assert_eq!(seen.unwrap(), [0, 1, 2, 33, 4, 5]);
    assert_eq!(ran.take(), [3]);
    assert_eq!(home.media_counters().writes, writes);
    assert_eq!(home.memo_stats().unwrap(), stats);
    let after = home.diagnostics().reading_stats();
    assert_eq!(
        (after.marked, after.admitted, after.nodes),
        (before.marked, before.admitted, before.nodes)
    );
}

#[test]
fn another_principals_memo_neither_answers_nor_changes_what_a_previewer_sees() {
    let observe = |warmed: bool| {
        let (home, merger, feature, parts) = workspace();
        edit(&merger, feature, |w| w.set(parts[0], Part::X, 90));
        let ran = Ran::default();
        if warmed {
            ran.persist(&home, &merger.pin().unwrap(), &parts);
            ran.take();
        }
        let supplier = principal(&home, "supplier", OWNER);
        let on_feature = ("supplier@feature", supplier);
        grant(&home, on_feature, OWNER, GrantTarget::Branch(feature));
        let governance = home.governance();
        let withheld = Grant::deny(
            governance.grant_id(b"withheld part"),
            supplier,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(parts[1].id()),
        );
        governance.grant(&withheld).unwrap();
        let supplier = home.session(supplier).unwrap();
        let review = supplier.branches().preview_merge(feature, None).unwrap();
        let seen = review.with_candidate(&review.resolutions(), |candidate| {
            ran.positions(&parts, |r, x| candidate.produce::<PartCount>(r, x))
        });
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

#[test]
fn a_candidate_that_refiles_a_row_out_of_reach_answers_from_no_memo() {
    let (home, editor, reader, (first, second, doc)) = super::posture_isolation::drive();
    let merge = &[Ability::Merge];
    let main = GrantTarget::Branch(MAIN);
    grant(&home, ("reader merges", reader.principal()), merge, main);
    let source = |name, refiled: bool| {
        let source = editor.branches().create(name).unwrap();
        let target = GrantTarget::Branch(source);
        grant(&home, (name, reader.principal()), merge, target);
        editor.branches().switch(source).unwrap();
        editor
            .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
                if refiled {
                    w.unrelate::<FiledIn>(doc, first)?;
                    w.relate::<FiledIn>(doc, second)?;
                }
                w.insert(Doc { size: 1 })
            })
            .and_then(Acted::executed)
            .unwrap();
        editor.branches().switch(MAIN).unwrap();
        source
    };
    let (kept, refiled) = (source("kept", false), source("refiled", true));
    let rows = [doc.id()];
    let reading = Reading::for_rows(b"seen", &rows);
    let runs = Cell::new(0);
    let size = |reads: &Confined<'_, Drive>| {
        runs.set(runs.get() + 1);
        Ok(reads.get(doc)?.map_or(-1, |doc| doc.size))
    };
    let pin = reader.pin().unwrap();
    let saved = home.produce_persisted::<SeenSize>(&pin, reading, size);
    assert_eq!((saved.unwrap(), runs.take()), (7, 1));
    let preview = |source| {
        let review = reader.branches().preview_merge(source, None).unwrap();
        let seen = review.with_candidate(&review.resolutions(), |candidate| {
            candidate.produce::<SeenSize>(reading, size)
        });
        (seen.unwrap(), runs.take())
    };
    assert_eq!(preview(kept), (7, 0));
    assert_eq!(preview(refiled), (-1, 1), "the merge hides the doc");
}

#[test]
fn preview_reuses_an_older_variant_without_changing_branch_state() {
    let (home, merger, _, parts) = workspace();
    let ran = Ran::default();
    let read = || {
        ran.positions(&parts[..1], |r, x| merger.pin()?.produce::<PartCount>(r, x))
            .unwrap()
    };
    assert_eq!(read(), [0]);
    edit(&merger, MAIN, |w| w.set(parts[0], Part::X, 7));
    assert_eq!(read(), [7]);
    assert_eq!(ran.take(), [0, 0]);
    let before = home.memo_stats().unwrap();
    let seen = merger
        .preview_act::<Edit, _, _>(
            merger.principal(),
            None,
            |w| w.set(parts[0], Part::X, 0),
            |_, pin| ran.positions(&parts[..1], |r, x| pin.produce::<PartCount>(r, x)),
        )
        .unwrap();
    assert_eq!(seen, [0]);
    assert_eq!(home.memo_stats().unwrap(), before);
    assert_eq!(read(), [7]);
    assert!(ran.take().is_empty());
}

#[test]
fn one_staged_diff_serves_all_readings_of_the_same_basis() {
    let (home, merger, _, parts) = workspace();
    let ran = Ran::default();
    ran.persist(&home, &merger.pin().unwrap(), &parts);
    ran.take();
    let before = home.diagnostics().reading_stats();
    let seen = merger
        .preview_act::<Edit, _, _>(
            merger.principal(),
            None,
            |w| w.set(parts[3], Part::X, 33),
            |_, pin| ran.positions(&parts, |r, x| pin.produce::<PartCount>(r, x)),
        )
        .unwrap();
    assert_eq!(seen, [0, 1, 2, 33, 4, 5]);
    assert_eq!(ran.take(), [3]);
    let diffs = home.diagnostics().reading_stats().preview_diffs - before.preview_diffs;
    assert_eq!(diffs, 1);
}

#[test]
fn repeated_cold_demands_in_one_inspection_execute_once() {
    let (_, merger, _, parts) = workspace();
    let ran = Ran::default();
    merger
        .preview_act::<Edit, _, _>(
            merger.principal(),
            None,
            |w| w.set(parts[0], Part::X, 42),
            |_, pin| {
                for _ in 0..8 {
                    let seen = ran.positions(&parts[..1], |r, x| pin.produce::<PartCount>(r, x))?;
                    assert_eq!(seen, [42]);
                }
                Ok(())
            },
        )
        .unwrap();
    let calls = ran.take();
    assert_eq!(calls, [0]);
}
