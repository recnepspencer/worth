//! A revised producer's memos retire, and with them every memo that read
//! through it, whatever else that one depends on.

use crate::suite::one_job::runs;

use super::*;

fn revised_under_a_quote_of(sizes_below: i64) {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 1);
    let pin = presser.pin().unwrap();
    persist(&home, &pin, &ids);
    let asked = Quoting::Sheet(Rendering::Of(ids[0]), sizes_below);
    let quoted = home.save::<Quote>(&pin, asked.clone()).unwrap();
    drop((pin, presser));

    let home: Home<Press> = ran.cold(&disk, home);
    let current = "weight, render and quote are current";
    assert_eq!(retire(&home, WHOLE), step(3, 0), "{current}");

    let home: Home<RevisedPress> = ran.cold(&disk, home);
    let presser = session(&home);
    assert_eq!(retire(&home, WHOLE), step(3, 2));
    ran.take();
    let pin = presser.pin().unwrap();
    assert_eq!(weights(&pin, &ids), [0]);
    assert_eq!(ran.take(), NONE, "the producer left alone keeps its memo");
    let revised = home.save::<RevisedQuote>(&pin, asked).unwrap();
    assert_eq!(revised, quoted + 1, "a revised sheet is one byte longer");
    assert_eq!(retire(&home, WHOLE), step(3, 0));
}

#[test]
fn a_revised_producer_retires_its_memos_and_those_that_read_through_it() {
    revised_under_a_quote_of(0);
}

#[test]
fn a_predicate_too_long_for_its_row_does_not_hide_a_revised_producer() {
    revised_under_a_quote_of(1 << 13);
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.render", question = Rendering, output = i64, reads(Plate::SIZE), memo = none)]
pub struct NumericRender;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.quote", question = Quoting, output = i64, reads(Plate::SIZE), uses(NumericQuote, NumericRender))]
pub struct NumericQuote;

impl Measured for i64 {
    fn measure(&self) -> i64 {
        *self
    }
}

press!(NumericPress, 1, NumericRender, NumericQuote, Ok::<_, Error>);

/// A quote that is given another, which is given a sheet. None reads a row.
fn quoted_through() -> Quoting {
    Quoting::Through(packed(&Quoting::Sheet(Rendering::Blank(7), 0)))
}

/// What `home` quotes, and how many quotes it ran for it.
fn quotes<P, W>(home: &Home<P>, who: EntityId) -> (i64, u64)
where
    P: worth_query_decl::lowering::ProgramScope + Declares<Producer, W>,
    W: WorthRecipe<Question = Quoting, Output = i64, Refusal = NoRefusal>,
{
    let pin = home.session(who).unwrap().pin().unwrap();
    let save = || home.save::<W>(&pin, quoted_through()).unwrap();
    runs::<_, W, _>(home, &pin, save)
}

#[test]
fn a_grandchild_with_no_row_reads_still_binds_its_version_and_output_schema() {
    for change_schema in [false, true] {
        let disk = RamDisk::new();
        let home: Home<Press> = open(&disk, config());
        let who = session(&home).principal();
        let sheet = blobs::BYTES as i64;
        assert_eq!(quotes::<_, Quote>(&home, who), (sheet, 2));
        assert_eq!(quotes::<_, Quote>(&home, who), (sheet, 0), "resident");
        let home: Home<Press> = cold(&disk, home);
        let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
        assert_eq!(quotes::<_, Quote>(&home, who), (sheet, 0), "durable");
        assert_eq!(
            worth_query_ops::OpsHome::new(&home).media_counters().writes,
            writes
        );
        if change_schema {
            let home: Home<NumericPress> = cold(&disk, home);
            assert_eq!(quotes::<_, NumericQuote>(&home, who), (7, 2));
        } else {
            let home: Home<RevisedPress> = cold(&disk, home);
            assert_eq!(quotes::<_, RevisedQuote>(&home, who), (sheet + 1, 2));
        }
    }
}
