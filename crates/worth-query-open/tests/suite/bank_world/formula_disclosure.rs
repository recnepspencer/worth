//! A formula written by staff who may not read what it reads tells them
//! nothing of it (S8): a formula reading a formula field withheld from its
//! writer is refused alike whatever that field holds, a write is judged
//! by the fields it names, never against what they held, and a formula
//! that fails on a withheld value lands alike and settles absent.

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{Ability, EntityRef, FormulaField};
use worth_query_host::{Draft, Error, Home, Session, SnapshotRead};

/// A home, its teller and scribe, and the assessment the teller wrote.
type World = (
    Home<Bank>,
    Session<Bank>,
    Session<Bank>,
    EntityRef<Assessment>,
);

use super::program::{
    act, act_teller, home, member, Assessment, Bank, BankOp, Regulator, NORTH, TELLER,
};

/// A scribe writes assessments but never reads their sensitive fields.
const SCRIBE: &[Ability] = &[Ability::Read, Ability::Write];

#[worth_query_host::action(name = "bank.failed_formula_write", writes(Assessment))]
pub fn failed_formula_write(
    w: &mut Draft<'_, Bank, FailedFormulaWrite>,
    row: EntityRef<Assessment>,
    gone: EntityRef<Regulator>,
) -> Result<(), Error> {
    let refused = w.edit_ordered(
        &[()],
        |_, _| Ok(()),
        |stage, ()| {
            stage.set(row, Assessment::HIDDEN, FormulaField::new("=base"))?;
            stage.set(row, Assessment::REGULATOR, Some(gone))
        },
    );
    assert!(refused.is_err(), "{refused:?}");
    w.set(row, Assessment::PROBE, FormulaField::new("=hidden + 1"))
}

/// A world whose assessment's withheld `probe` and `hidden` formulas and
/// `score` are as given.
fn world((probe, hidden): (&str, &str), score: i64) -> World {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let scribe = member(&home, "scribe", SCRIBE);
    let row = act_teller(
        &teller,
        [
            BankOp::InScope { scope: NORTH },
            BankOp::InsertAssessment {
                base: 10,
                score,
                probe: worth_query_decl::BoundedString::new(probe).unwrap(),
                hidden: worth_query_decl::BoundedString::new(hidden).unwrap(),
            },
        ],
    )
    .unwrap()
    .assessments[0];
    (home, teller, scribe, row)
}

#[test]
fn a_formula_reading_a_withheld_formula_is_refused_alike_whatever_it_holds() {
    let written = |hidden: &str, teller: bool| {
        let (_home, staff, scribe, row) = world(("=0", hidden), 1);
        let writer = if teller { &staff } else { &scribe };
        let probe = act_teller(
            writer,
            [BankOp::SetAssessmentProbe {
                assessment: row,
                source: worth_query_decl::BoundedString::new("=hidden + 1").unwrap(),
            }],
        )
        .map(|_| ());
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
        let written = act_teller(
            &scribe,
            [BankOp::SetAssessmentProbe {
                assessment: row,
                source: worth_query_decl::BoundedString::new("=hidden + 1").unwrap(),
            }],
        )
        .map(|_| ());
        format!("{written:?}")
    };
    let same = rewritten("=hidden + 1");
    assert_eq!(same, rewritten("=0"));
    assert!(same.contains("withheld from its writer"), "{same}");
}

/// Writing both formulas in one action names every formula it holds, so
/// a formula reading another is judged by the source written, never by
/// what the row held.
#[test]
fn a_whole_row_written_names_every_formula_it_holds() {
    let write_both = |hidden: &str| {
        let (_home, _teller, scribe, row) = world(("=0", hidden), 1);
        let written = act_teller(
            &scribe,
            [
                BankOp::SetAssessmentHidden {
                    assessment: row,
                    source: worth_query_decl::BoundedString::new("=base").unwrap(),
                },
                BankOp::SetAssessmentProbe {
                    assessment: row,
                    source: worth_query_decl::BoundedString::new("=hidden + 1").unwrap(),
                },
            ],
        )
        .map(|_| ());
        format!("{written:?}")
    };
    let kept = write_both("=base");
    assert_eq!(kept, write_both("=score"));
    assert_eq!(kept, "Ok(())");
}

/// A formula the scribe wrote earlier in the same attempt is theirs to
/// read: one reading it is judged by its source.
#[test]
fn a_formula_reads_one_its_writer_wrote_in_the_attempt() {
    let (_home, _teller, scribe, row) = world(("=0", "=probe + 1"), 1);
    let written = act_teller(
        &scribe,
        [
            BankOp::SetAssessmentHidden {
                assessment: row,
                source: worth_query_decl::BoundedString::new("=base").unwrap(),
            },
            BankOp::SetAssessmentProbe {
                assessment: row,
                source: worth_query_decl::BoundedString::new("=hidden + 1").unwrap(),
            },
        ],
    )
    .map(|_| ());
    assert_eq!(format!("{written:?}"), "Ok(())");
}

/// A write that fails names nothing: a rolled-back stage refused for
/// naming a regulator since deleted leaves the formulas it held withheld,
/// so a formula then reading one is refused alike whatever it holds.
#[test]
fn a_failed_write_makes_no_withheld_formula_its_writers() {
    let written = |hidden: &str| {
        let (_home, teller, scribe, row) = world(("=0", hidden), 1);
        let gone = act_teller(&teller, [BankOp::InsertRegulator { code: 7 }])
            .unwrap()
            .regulators[0];
        act_teller(&teller, [BankOp::DeleteRegulator { regulator: gone }]).unwrap();
        let written = act(&scribe, FailedFormulaWrite { row, gone });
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
        let landed = act_teller(
            &scribe,
            [BankOp::SetAssessmentProbe {
                assessment: row,
                source: worth_query_decl::BoundedString::new("=base / score").unwrap(),
            }],
        )
        .map(|_| ());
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
