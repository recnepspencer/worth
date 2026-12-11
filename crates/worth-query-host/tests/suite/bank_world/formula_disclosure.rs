//! A formula written by staff who may not read what it reads tells them
//! nothing of it (S8): a formula reading a formula field withheld from its
//! writer is refused alike whatever that field holds, and a formula that
//! fails on a withheld value lands alike and settles absent.

use worth_query_decl::{Disclosed, EntityRef, FormulaField};
use worth_query_host::{Ability, Home, Session};

use super::program::{act, home, member, Assessment, Bank, Teller, NORTH, TELLER};

/// A scribe writes assessments but never reads their sensitive fields.
const SCRIBE: &[Ability] = &[Ability::Read, Ability::Write];

/// A home holding one assessment whose withheld `hidden` formula and
/// `score` are as given, with the teller who wrote it and a scribe.
fn world(
    hidden: &str,
    score: i64,
) -> (
    Home<Bank>,
    Session<Bank>,
    Session<Bank>,
    EntityRef<Assessment>,
) {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let scribe = member(&home, "scribe", SCRIBE);
    let row = act::<Teller, _>(&teller, |w| {
        w.in_scope(NORTH);
        w.insert(Assessment {
            base: 10,
            score,
            probe: FormulaField::new("=0"),
            hidden: FormulaField::new(hidden),
        })
    })
    .unwrap();
    (home, teller, scribe, row)
}

#[test]
fn a_formula_reading_a_withheld_formula_is_refused_alike_whatever_it_holds() {
    let written = |hidden: &str, teller: bool| {
        let (_home, staff, scribe, row) = world(hidden, 1);
        let writer = if teller { &staff } else { &scribe };
        let probe = act::<Teller, _>(writer, |w| {
            w.set_formula(row, Assessment::PROBE, "=hidden + 1")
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

#[test]
fn a_formula_failing_on_a_withheld_value_lands_alike_and_settles_absent() {
    let settled = |score: i64| {
        let (_home, teller, scribe, row) = world("=base", score);
        let landed = act::<Teller, _>(&scribe, |w| {
            w.set_formula(row, Assessment::PROBE, "=base / score")
        });
        let landed = format!("{landed:?}");
        let seen = |who: &Session<Bank>| who.pin().unwrap().evaluated(row, Assessment::PROBE);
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
