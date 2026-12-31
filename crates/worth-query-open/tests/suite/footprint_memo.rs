//! The tier-two memo is keyed by footprint, not by head: editing one of
//! 200 independent entities moves only the one reading whose footprint
//! holds it (199 of 200 reused), an edit outside a producer's read set
//! moves no table reading, the memo never holds more than its budget, a
//! recipe that reads what it does not declare refuses, and a reading through
//! a commit whose edges differ from the head's is never served at the head.

use crate::suite::one_job::AskOnce;
use std::num::NonZeroUsize;
use worth_query_host::SnapshotRead;

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Error, Home, PinnedSnapshot, Run};
use worth_query_open::MemoBudget;

use super::fixture::{
    config, counting_home, editor_home, observed, open_on, principal, text, Cad, CadOp, CadOps,
    Count, DeletePart, EditCad, Memo, Part, PartCount, SetPartX, Vault, EDITOR,
};

fn parts(session: &worth_query_host::Session<Cad>, count: usize) -> Vec<EntityRef<Part>> {
    let ops = (0..count)
        .map(|i| CadOp::InsertPart {
            scope: None,
            name: text(&format!("p{i}")),
            x: i as i64,
            y: 0,
            cost: None,
            notes: None,
        })
        .collect();
    session
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .parts
}

/// One reading per part, each of its own row alone.
fn readings(
    home: &Home<Cad>,
    snapshot: &PinnedSnapshot<Cad>,
    ids: &[EntityRef<Part>],
) -> Vec<(u64, Memo)> {
    ids.iter()
        .map(|id| observed(home, || snapshot.once::<PartCount>(Count::X(*id)).unwrap()))
        .collect()
}

#[test]
fn editing_one_of_two_hundred_entities_reuses_the_other_one_hundred_ninety_nine_readings() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 200);
    let first = readings(&home, &editor.pin().unwrap(), &ids);
    assert!(first.iter().all(|(_, tag)| *tag == Memo::Produced));
    editor
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: ids[17],
            x: 999,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let before = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    let pin = editor.pin().unwrap();
    let start = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .question_stats::<PartCount>(&pin, None)
        .unwrap();
    let second = readings(&home, &pin, &ids);
    let delta = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .question_stats::<PartCount>(&pin, None)
        .unwrap()
        .since(start)
        .unwrap();
    assert_eq!(
        (
            delta.settlement.executions,
            delta.memo_hits,
            delta.settlement.footprint_skips
        ),
        (1, 199, 199)
    );
    worth_query_ops::OpsHome::new(&home)
        .reset_producer_stats()
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<PartCount>(&pin, None)
            .unwrap(),
        Default::default()
    );
    let produced: Vec<usize> = (second.iter().enumerate())
        .filter(|(_, (_, tag))| *tag == Memo::Produced)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(produced, [17], "only the edited entity's reading reruns");
    assert_eq!(second[17].0, 999);
    assert_eq!(second[16].0, 16);
    let after = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(after.hits - before.hits, 199);
}

#[test]
fn an_answer_that_read_nothing_is_reused_only_for_an_equal_question() {
    let (home, editor) = editor_home();
    let id = parts(&editor, 1)[0];
    let constant = |n: u64| {
        let pin = editor.pin().unwrap();
        observed(&home, || pin.once::<PartCount>(Count::Constant(n)).unwrap())
    };
    assert_eq!(constant(9), (9, Memo::Produced));
    editor
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: id,
            x: 7,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(constant(9), (9, Memo::Reused));
    assert_eq!(constant(16), (16, Memo::Produced));
}

#[test]
fn an_edit_outside_a_producers_read_set_reuses_its_table_reading() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 3);
    let count = |snapshot: &PinnedSnapshot<Cad>| {
        observed(&home, || snapshot.once::<PartCount>(Count::Page).unwrap())
    };
    assert_eq!(count(&editor.pin().unwrap()).1, Memo::Produced);
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(&editor.pin().unwrap()).1, Memo::Reused);
    editor
        .act(Run::fresh(crate::suite::fixture::SetPartY {
            part: ids[0],
            y: 4,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(&editor.pin().unwrap()).1, Memo::Produced);
}

#[test]
fn the_memo_budget_bounds_resident_outputs_by_evicting_the_least_recently_used() {
    let budget = MemoBudget::entries(NonZeroUsize::new(50).unwrap());
    let home = open_on(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        config().memo_budget(budget),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ids = parts(&editor, 200);
    let snapshot = editor.pin().unwrap();
    readings(&home, &snapshot, &ids);
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(stats.resident, 50);
    assert_eq!(stats.evictions, 150);
    let recent = readings(&home, &snapshot, &ids[150..]);
    assert!(
        recent.iter().all(|(_, tag)| *tag == Memo::Reused),
        "the 50 newest stay resident"
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        50
    );
}

#[test]
fn a_required_row_a_reader_may_not_see_is_not_found_and_an_optional_one_is_absent() {
    use super::fixture::{drive_home, SeenSize};
    use super::posture_isolation::{drive_in, refile};

    let home = drive_home(|reads, doc| {
        let seen = reads.get_row(*doc)?.map(|row| row.size);
        let required = reads.row(*doc).map(|row| row.size);
        match seen {
            Some(size) => assert_eq!(required?, size),
            None => {
                assert!(matches!(required, Err(ref __e) if __e.not_found() == Some(doc.id())));
                return Err(worth_query_host::Error::not_found_entity(doc.id()).into());
            }
        }
        Ok(seen.unwrap())
    });
    let (_home, editor, reader, (first, second, doc)) = drive_in(home);
    assert_eq!(reader.pin().unwrap().once::<SeenSize>(doc).unwrap(), 7);
    refile(&editor, doc, (first, second));
    let hidden = reader.pin().unwrap().once::<SeenSize>(doc);
    assert!(matches!(hidden, Err(ref __e) if __e.not_found() == Some(doc.id())));
}

#[test]
fn a_recipe_that_reads_a_row_it_does_not_declare_refuses() {
    let vaults: std::sync::Arc<std::sync::OnceLock<EntityRef<Vault>>> = Default::default();
    let stored = vaults.clone();
    let home = counting_home(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        config(),
        move |reads, _| Ok(u64::from(reads.exists(*stored.get().unwrap())?)),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let stored = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .vaults[0];
    vaults.set(stored).unwrap();
    let outside = editor.pin().unwrap().once::<PartCount>(Count::All);
    assert!(
        matches!(
            outside,
            Err(ref __e) if __e.code() == "HOST_OUTSIDE_FOOTPRINT"),
        "{outside:?}"
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
}

#[test]
fn a_reading_through_an_older_commits_edges_is_never_reused_at_the_head() {
    use super::posture_isolation::{drive, refile, seen, seen_through};
    let (home, editor, reader, (first, second, doc)) = drive();
    refile(&editor, doc, (first, second));
    let older = reader.pin().unwrap();
    refile(&editor, doc, (second, first));
    // Under the posture that stands now, the older commit still files the
    // doc where the reader may not see it; the head files it back.
    assert_eq!(seen_through(&home, &older, doc), (-1, Memo::Produced));
    assert_eq!(
        seen(&home, &reader, doc),
        (7, Memo::Produced),
        "the head's edges disclose the doc: the older commit's reading is not its answer"
    );
    assert_eq!(seen_through(&home, &older, doc), (-1, Memo::Reused));
}

/// What `Count::Exists` answers of a deleted part once the reader's rights
/// are revoked at the clock's sample number `at`, if it takes so many.
fn deleted_while_revoked(at: usize) -> Option<Result<u64, Error>> {
    use super::bookmark_races::race_clock;
    use super::fixture::{config_at, SCOPE};
    use worth_query_host::GrantTarget;
    use worth_query_open::{RamDisk, RamMedia};

    let clock = race_clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = parts(&editor, 1)[0];
    let count = |pin: &PinnedSnapshot<Cad>| pin.once::<PartCount>(Count::Exists(part));
    assert_eq!(count(&editor.pin().unwrap()).unwrap(), 1);
    editor
        .act(Run::fresh(DeletePart { part }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    clock.arm(at, move || {
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"editor"),
            )
        })
        .unwrap();
    });
    let answer = count(&pin);
    clock.ran().then_some(answer)
}

#[test]
fn a_reopened_footprint_under_revoked_rights_cannot_hide_a_deletion() {
    // The first sample selects the audience. A later one reopens the old
    // commit, where a newly hidden row would look just like a deletion.
    let raced: Vec<_> = (0..).map_while(deleted_while_revoked).collect();
    assert!(raced.len() > 2, "{raced:?}");
    for (at, answer) in raced.iter().enumerate() {
        assert!(
            matches!(answer, Ok(0))
                || matches!(answer, Err(e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "sample {at}: {answer:?}"
        );
    }
}

mod discovered;
mod durable_lookup;
mod memo_writer;
mod nested;
mod outer_reads;
mod persisted_causes;
mod predicates;
mod saves;
mod sharing;

#[test]
fn operator_samples_isolate_readings_and_hidden_work_across_principals() {
    use super::fixture::entrant;
    let world = |hidden| {
        let (home, editor) = editor_home();
        let supplier = home.session(entrant(&home, "supplier")).unwrap();
        let ids = parts(&editor, hidden);
        let pin = supplier.pin().unwrap();
        let (key, other) = (Count::Page.tagged(0), Count::Page.tagged(1));
        let sample = |q| {
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<PartCount>(&pin, q)
                .unwrap()
        };
        let start = sample(Some(&key));
        let all = sample(None);
        for question in [&key, &other, &key] {
            assert_eq!(pin.once::<PartCount>(question.clone()).unwrap(), 0);
        }
        let editor_pin = editor.pin().unwrap();
        readings(&home, &editor_pin, &ids);
        let visible = editor_pin.once::<PartCount>(key.clone()).unwrap();
        assert_eq!(visible, hidden.min(2) as u64);
        let exact = sample(Some(&key)).since(start).unwrap();
        let total = sample(None).since(all).unwrap();
        assert_eq!(
            (
                exact.settlement.executions,
                exact.memo_hits,
                exact.memo_misses
            ),
            (1, 1, 1)
        );
        assert_eq!(
            (
                total.settlement.executions,
                total.memo_hits,
                total.memo_misses
            ),
            (2, 1, 2)
        );
        (exact, total)
    };
    assert_eq!(world(1), world(5));
}
mod asked;
mod frontier;
mod gestures;
mod included_reads;
mod persisted_columns;
mod selection;
