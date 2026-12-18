//! The tier-two memo is keyed by footprint, not by head: editing one of
//! 200 independent entities moves only the one reading whose footprint
//! holds it (199 of 200 reused), an edit outside a producer's read set
//! moves no table reading, the memo never holds more than its budget, a
//! reading that reads outside its footprint refuses, and a reading through
//! a commit whose edges differ from the head's is never served at the head.

use std::num::NonZeroUsize;

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Error, Home, MemoBudget, PinnedSnapshot, Reading, Run};

use super::fixture::{
    config, editor_home, observed, open_on, part, principal, text, Cad, Edit, Memo, Part,
    PartCount, Vault, EDITOR,
};

fn parts(session: &worth_query_host::Session<Cad>, count: usize) -> Vec<EntityRef<Part>> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            (0..count)
                .map(|i| w.insert(part(&format!("p{i}"), i as i64, 0)))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn vault() -> Vault {
    Vault {
        label: text("v"),
        pin: None,
        drawing: None,
    }
}

/// One reading per part, each declaring only its own row.
fn readings(
    home: &Home<Cad>,
    snapshot: &PinnedSnapshot<Cad>,
    ids: &[EntityRef<Part>],
) -> Vec<(u64, Memo)> {
    ids.iter()
        .map(|id| {
            let key = id.id().to_le_bytes();
            let rows = [id.id()];
            let reading = Reading::for_rows(&key, &rows);
            observed(home, || {
                snapshot
                    .produce::<PartCount>(reading, |reads| Ok(reads.view(*id)?.x as u64))
                    .unwrap()
            })
        })
        .collect()
}

#[test]
fn editing_one_of_two_hundred_entities_reuses_the_other_one_hundred_ninety_nine_readings() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 200);
    let first = readings(&home, &editor.pin().unwrap(), &ids);
    assert!(first.iter().all(|(_, tag)| *tag == Memo::Produced));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ids[17], Part::X, 999)
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = home.memo_stats().unwrap();
    let pin = editor.pin().unwrap();
    let start = home.reading_stats::<PartCount>(&pin, None).unwrap();
    let second = readings(&home, &pin, &ids);
    let delta = home
        .reading_stats::<PartCount>(&pin, None)
        .unwrap()
        .since(start);
    assert_eq!(
        (delta.executions, delta.memo_hits, delta.footprint_skips),
        (1, 199, 199)
    );
    home.reset_producer_stats().unwrap();
    assert_eq!(
        home.reading_stats::<PartCount>(&pin, None).unwrap(),
        Default::default()
    );
    let produced: Vec<usize> = (second.iter().enumerate())
        .filter(|(_, (_, tag))| *tag == Memo::Produced)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(produced, [17], "only the edited entity's reading reruns");
    assert_eq!(second[17].0, 999);
    assert_eq!(second[16].0, 16);
    let after = home.memo_stats().unwrap();
    assert_eq!(after.hits - before.hits, 199);
    assert_eq!(
        after.restarts, 0,
        "the edit advanced the versions, it did not restart them"
    );
}

#[test]
fn self_contained_untracked_reuses_only_matching_inputs_across_row_edits() {
    let (home, editor) = editor_home();
    let id = parts(&editor, 1)[0];
    let square = |side: u8| {
        let pin = editor.pin().unwrap();
        let inputs = [side];
        observed(&home, || {
            pin.produce::<PartCount>(Reading::self_contained_untracked(&inputs), |_| {
                Ok(u64::from(side).pow(2))
            })
            .unwrap()
        })
    };
    assert_eq!(square(3), (9, Memo::Produced));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Part::X, 7)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(square(3), (9, Memo::Reused));
    assert_eq!(square(4), (16, Memo::Produced));
}

#[test]
fn an_edit_outside_a_producers_read_set_reuses_its_table_reading() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 3);
    let count = |snapshot: &PinnedSnapshot<Cad>| {
        observed(&home, || {
            snapshot
                .produce::<PartCount>(Reading::of(b"all"), |reads| {
                    let page = reads.query(super::fixture::PartsByName)?;
                    Ok(page.rows().len() as u64)
                })
                .unwrap()
        })
    };
    assert_eq!(count(&editor.pin().unwrap()).1, Memo::Produced);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.insert(vault()))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(&editor.pin().unwrap()).1, Memo::Reused);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(ids[0], Part::Y, 4)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(&editor.pin().unwrap()).1, Memo::Produced);
}

#[test]
fn the_memo_budget_bounds_resident_outputs_by_evicting_the_least_recently_used() {
    let budget = MemoBudget::entries(NonZeroUsize::new(50).unwrap());
    let home = open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        config().memo_budget(budget),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ids = parts(&editor, 200);
    let snapshot = editor.pin().unwrap();
    readings(&home, &snapshot, &ids);
    let stats = home.memo_stats().unwrap();
    assert_eq!(stats.resident, 50);
    assert_eq!(stats.evictions, 150);
    let recent = readings(&home, &snapshot, &ids[150..]);
    assert!(
        recent.iter().all(|(_, tag)| *tag == Memo::Reused),
        "the 50 newest stay resident"
    );
    assert_eq!(home.memo_stats().unwrap().resident, 50);
}

#[test]
fn confined_full_reads_distinguish_hidden_rows_from_reads_outside_the_footprint() {
    use super::fixture::SeenSize;
    use super::posture_isolation::{drive, refile};

    let (_home, editor, reader, (first, second, doc)) = drive();
    let rows = [doc.id()];
    let reading = Reading::of(b"size").rows(&rows);
    let pin = reader.pin().unwrap();
    let size = pin.produce::<SeenSize>(reading, |reads| {
        assert_eq!(reads.get(doc)?.map(|row| row.size), Some(7));
        Ok(reads.row(doc)?.size)
    });
    assert_eq!(size.unwrap(), 7);

    pin.produce::<SeenSize>(Reading::self_contained_untracked(b"excluded"), |reads| {
        assert!(matches!(
            reads.get(doc),
            Err(Error::OutsideFootprint { .. })
        ));
        assert!(matches!(
            reads.row(doc),
            Err(Error::OutsideFootprint { .. })
        ));
        Ok(0)
    })
    .unwrap();

    refile(&editor, doc, (first, second));
    let hidden = reader.pin().unwrap().produce::<SeenSize>(reading, |reads| {
        assert!(reads.get(doc)?.is_none());
        Ok(reads.row(doc)?.size)
    });
    assert!(matches!(hidden, Err(Error::NotFound(id)) if id == doc.id()));
}

#[test]
fn a_reading_that_reads_outside_its_footprint_refuses() {
    let (_home, editor) = editor_home();
    let ids = parts(&editor, 2);
    let (vault, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.insert(vault()))
        .and_then(Acted::executed)
        .unwrap();
    let snapshot = editor.pin().unwrap();
    let rows = [ids[0].id()];
    let other_row = snapshot.produce::<PartCount>(Reading::for_rows(b"a", &rows), |reads| {
        Ok(reads.view(ids[1])?.x as u64)
    });
    assert!(
        matches!(
            other_row,
            Err(Error::OutsideFootprint {
                reading: "cad.part_count",
                row: "cad.part"
            })
        ),
        "{other_row:?}"
    );
    let other_entity = snapshot.produce::<PartCount>(Reading::of(b"b"), |reads| {
        Ok(u64::from(reads.exists(vault)?))
    });
    assert!(
        matches!(
            other_entity,
            Err(Error::OutsideFootprint {
                row: "cad.vault",
                ..
            })
        ),
        "{other_entity:?}"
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

#[test]
fn a_reopened_footprint_under_revoked_rights_cannot_hide_a_deletion() {
    use super::bookmark_races::race_clock;
    use super::fixture::{config_at, SCOPE};
    use worth_query_host::{GrantTarget, RamDisk, RamMedia};

    let clock = race_clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let part = parts(&editor, 1)[0];
    let rows = [part.id()];
    let count = |pin: &PinnedSnapshot<Cad>| {
        pin.produce::<PartCount>(Reading::of(b"count").rows(&rows), |r| {
            Ok(u64::from(r.exists(part)?))
        })
        .unwrap()
    };
    assert_eq!(count(&editor.pin().unwrap()), 1);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(part))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    // The first clock sample selects the audience. The second reopens the
    // old commit, where a newly hidden row would look just like a deletion.
    clock.arm(1, move || {
        let governance = home.governance();
        governance
            .revoke(GrantTarget::Scope(SCOPE), governance.grant_id(b"editor"))
            .unwrap();
    });
    let result = count(&pin);
    assert!(clock.ran());
    assert_eq!(result, 0);
}

mod sharing;

#[cfg(debug_assertions)]
#[test]
fn persisted_producer_refuses_outer_reads_and_unwinds_before_retry() {
    use super::fixture::PartsByName;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let (home, session) = editor_home();
    let pin = session.pin().unwrap();
    let reading = Reading::of(b"guard");
    let attempt = catch_unwind(AssertUnwindSafe(|| {
        home.produce_persisted::<PartCount>(&pin, reading, |_| {
            Ok(pin.query(PartsByName)?.rows().len() as u64)
        })
    }));
    assert!(attempt.is_err());
    assert!(pin.query(PartsByName).unwrap().rows().is_empty());
    let count = home
        .produce_persisted::<PartCount>(&pin, reading, |reads| {
            Ok(reads.query(PartsByName)?.rows().len() as u64)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn operator_samples_isolate_readings_and_hidden_work_across_principals() {
    use super::fixture::{entrant, PartsByName};
    let world = |hidden| {
        let (home, editor) = editor_home();
        let supplier = home.session(entrant(&home, "supplier")).unwrap();
        let ids = parts(&editor, hidden);
        let pin = supplier.pin().unwrap();
        let key = Reading::of(b"supplier");
        let sample = |r| home.reading_stats::<PartCount>(&pin, r).unwrap();
        let start = sample(Some(key));
        let all = sample(None);
        let other = Reading::of(b"other");
        for r in [key, other, key] {
            let count = pin
                .produce::<PartCount>(r, |reads| Ok(reads.query(PartsByName)?.rows().len() as u64))
                .unwrap();
            assert_eq!(count, 0);
        }
        let editor_pin = editor.pin().unwrap();
        readings(&home, &editor_pin, &ids);
        let visible = editor_pin
            .produce::<PartCount>(key, |reads| {
                Ok(reads.query(PartsByName)?.rows().len() as u64)
            })
            .unwrap();
        assert_eq!(visible, hidden.min(2) as u64);
        let exact = sample(Some(key)).since(start);
        let total = sample(None).since(all);
        assert_eq!(
            (exact.executions, exact.memo_hits, exact.memo_misses),
            (1, 1, 1)
        );
        assert_eq!(
            (total.executions, total.memo_hits, total.memo_misses),
            (2, 1, 2)
        );
        (exact, total)
    };
    assert_eq!(world(1), world(5));
}
