//! A formula written by staff who may not read what it reads tells them
//! nothing of it (S8): a formula reading a formula field withheld from its
//! writer is refused alike whatever that field holds, a write is judged
//! by the fields it names, never against what they held, and a formula
//! that fails on a withheld value lands alike and settles absent.

use worth_query_decl::lowering::{Disclosed, FormulaField};
use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{Home, Session};

/// A home, its teller and scribe, and the assessment the teller wrote.
type World = (
    Home<Bank>,
    Session<Bank>,
    Session<Bank>,
    EntityRef<Assessment>,
);

use super::program::{act, home, member, Assessment, Bank, Regulator, Teller, NORTH, TELLER};

/// A scribe writes assessments but never reads their sensitive fields.
const SCRIBE: &[Ability] = &[Ability::Read, Ability::Write];

/// A world whose assessment's withheld `probe` and `hidden` formulas and
/// `score` are as given.
fn world((probe, hidden): (&str, &str), score: i64) -> World {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let scribe = member(&home, "scribe", SCRIBE);
    let row = act::<Teller, _>(&teller, |w| {
        w.in_scope(NORTH);
        w.insert(Assessment {
            regulator: None,
            base: 10,
            score,
            probe: FormulaField::new(probe),
            hidden: FormulaField::new(hidden),
        })
    })
    .unwrap();
    (home, teller, scribe, row)
}

#[test]
fn a_formula_reading_a_withheld_formula_is_refused_alike_whatever_it_holds() {
    let written = |hidden: &str, teller: bool| {
        let (_home, staff, scribe, row) = world(("=0", hidden), 1);
        let writer = if teller { &staff } else { &scribe };
        let probe = act::<Teller, _>(writer, |w| {
            w.set(
                row,
                Assessment::PROBE,
                worth_query_decl::lowering::FormulaField::new("=hidden + 1"),
            )
        });
        format!("{probe:?}")
    };
    // `=probe + 1` closes a cycle through the probe; `=base` does not.
    let closing = written("=probe + 1", false);
    assert_eq!(closing, written("=base", false));
    assert!(closing.contains("withheld from its writer"), "{closing}");
    // Staff who may read the hidden formula are told of the cycle.
    assert!(written("=probe + 1", true).contains("a cycle"));
    assert_eq!(written("=base", true), "Ok(())");
}

/// Rewriting a withheld formula with the source it already holds is
/// judged as any other source: the scribe never learns it matched.
#[test]
fn rewriting_a_withheld_formula_as_it_stood_is_judged_alike() {
    let rewritten = |probe: &str| {
        let (_home, _teller, scribe, row) = world((probe, "=base"), 1);
        let written = act::<Teller, _>(&scribe, |w| {
            w.set(
                row,
                Assessment::PROBE,
                worth_query_decl::lowering::FormulaField::new("=hidden + 1"),
            )
        });
        format!("{written:?}")
    };
    let same = rewritten("=hidden + 1");
    assert_eq!(same, rewritten("=0"));
    assert!(same.contains("withheld from its writer"), "{same}");
}

/// A whole row written names every formula it holds, so a formula reading
/// another is judged by the source written, never by what the row held.
#[test]
fn a_whole_row_written_names_every_formula_it_holds() {
    let put = |hidden: &str| {
        let (_home, _teller, scribe, row) = world(("=0", hidden), 1);
        let written = act::<Teller, _>(&scribe, |w| {
            let whole = Assessment {
                regulator: None,
                base: 10,
                score: 1,
                probe: FormulaField::new("=hidden + 1"),
                hidden: FormulaField::new("=base"),
            };
            w.put(row, whole)
        });
        format!("{written:?}")
    };
    let kept = put("=base");
    assert_eq!(kept, put("=score"));
    assert_eq!(kept, "Ok(())");
}

/// A formula the scribe wrote earlier in the same attempt is theirs to
/// read: one reading it is judged by its source.
#[test]
fn a_formula_reads_one_its_writer_wrote_in_the_attempt() {
    let (_home, _teller, scribe, row) = world(("=0", "=probe + 1"), 1);
    let written = act::<Teller, _>(&scribe, |w| {
        w.set(
            row,
            Assessment::HIDDEN,
            worth_query_decl::lowering::FormulaField::new("=base"),
        )?;
        w.set(
            row,
            Assessment::PROBE,
            worth_query_decl::lowering::FormulaField::new("=hidden + 1"),
        )
    });
    assert_eq!(format!("{written:?}"), "Ok(())");
}

/// A write that fails names nothing: a whole row refused for naming a
/// regulator since deleted leaves the formulas it held withheld, so a
/// formula then reading one is refused alike whatever it holds.
#[test]
fn a_failed_write_makes_no_withheld_formula_its_writers() {
    let written = |hidden: &str| {
        let (_home, teller, scribe, row) = world(("=0", hidden), 1);
        let gone = act::<Teller, _>(&teller, |w| w.insert_home(Regulator { code: 7 })).unwrap();
        act::<Teller, _>(&teller, |w| w.delete_home(gone)).unwrap();
        let written = act::<Teller, _>(&scribe, |w| {
            let whole = Assessment {
                regulator: Some(gone),
                base: 10,
                score: 1,
                probe: FormulaField::new("=0"),
                hidden: FormulaField::new("=base"),
            };
            let refused = w.put(row, whole);
            assert!(refused.is_err(), "{refused:?}");
            w.set(
                row,
                Assessment::PROBE,
                worth_query_decl::lowering::FormulaField::new("=hidden + 1"),
            )
        });
        format!("{written:?}")
    };
    let closing = written("=probe + 1");
    assert_eq!(closing, written("=base"));
    assert!(closing.contains("withheld from its writer"), "{closing}");
}

#[test]
fn a_formula_failing_on_a_withheld_value_lands_alike_and_settles_absent() {
    let settled = |score: i64| {
        let (_home, teller, scribe, row) = world(("=0", "=base"), score);
        let landed = act::<Teller, _>(&scribe, |w| {
            w.set(
                row,
                Assessment::PROBE,
                worth_query_decl::lowering::FormulaField::new("=base / score"),
            )
        });
        let landed = format!("{landed:?}");
        let seen = |who: &Session<Bank>| who.pin().unwrap().formula_value(row, Assessment::PROBE);
        (landed, seen(&scribe).unwrap(), seen(&teller).unwrap())
    };
    let (zero, five) = (settled(0), settled(5));
    assert_eq!(
        (&zero.0, &zero.1),
        (&five.0, &five.1),
        "the scribe tells no score"
    );
    assert_eq!(zero.0, "Ok(())");
    assert_eq!(zero.1, Disclosed::Withheld);
    assert_eq!((zero.2, five.2), (Disclosed::Absent, Disclosed::Present(2)));
}

use worth_query_host::SnapshotRead;
