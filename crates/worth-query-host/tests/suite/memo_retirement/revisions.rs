//! A revised producer's memos retire, and with them every memo that read
//! through it, whatever else that one depends on.

use worth_query_decl::Query;

use super::*;

/// A quote of `plate` that reads its sheet from `R` and, given any `sizes`,
/// the plates of those sizes.
fn quote<P, R>(home: &Home<P>, pin: &PinnedSnapshot<P>, plate: Id, sizes: &[i64]) -> i64
where
    P: Declares<Entity, Plate> + Declares<Query, Sized>,
    P: Declares<Producer, Quote> + Declares<Producer, R>,
    R: WorthProducer<Output = Sheet>,
{
    let rows = [plate.id()];
    let reading = Reading::for_rows(b"quote", &rows).with_queries();
    home.produce_persisted::<Quote>(pin, reading, |reads| {
        let sheet = reads.produce::<R, _, _>(Reading::for_rows(b"sheet", &rows), |reads| {
            blobs::sheet(reads.row(plate)?.size)
        })?;
        let like = match sizes.to_vec() {
            sizes if sizes.is_empty() => 0,
            sizes => reads.query_all(Sized { sizes })?.len(),
        };
        Ok((sheet.as_bytes().len() + like) as i64)
    })
    .unwrap()
}

fn revised_under_a_quote_of(sizes: &[i64]) {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 1);
    let pin = presser.pin().unwrap();
    ran.persist(&home, &pin, &ids);
    let quoted = quote::<Press, Render>(&home, &pin, ids[0], sizes);
    drop((pin, presser));

    let home: Home<Press> = cold(&disk, home);
    let current = "weight, render and quote are current";
    assert_eq!(retire(&home, WHOLE), step(3, 0), "{current}");

    let home: Home<RevisedPress> = cold(&disk, home);
    let presser = session(&home);
    assert_eq!(retire(&home, WHOLE), step(3, 2));
    ran.take();
    let pin = presser.pin().unwrap();
    assert_eq!(ran.weights(&pin, &ids), [0]);
    assert_eq!(ran.take(), NONE, "the producer left alone keeps its memo");
    assert_eq!(
        quote::<RevisedPress, RevisedRender>(&home, &pin, ids[0], sizes),
        quoted
    );
    assert_eq!(retire(&home, WHOLE), step(3, 0));
}

#[test]
fn a_revised_producer_retires_its_memos_and_those_that_read_through_it() {
    revised_under_a_quote_of(&[]);
}

#[test]
fn a_predicate_too_long_for_its_row_does_not_hide_a_revised_producer() {
    let sizes: Vec<i64> = (0..1 << 13).collect();
    revised_under_a_quote_of(&sizes);
}
