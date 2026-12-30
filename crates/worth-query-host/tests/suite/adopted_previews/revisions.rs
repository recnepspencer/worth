//! What a producer or the program computed before it was revised answers
//! nothing after.

use super::*;

/// What runs for the total under `P`, once `Mill` landed and adopted it.
fn after_reopening_as<P, A>() -> Vec<usize>
where
    P: WorthProgram + Declares<Entity, Blank> + Declares<Producer, A> + Declares<Producer, Total>,
    A: WorthProducer<Output = i64, Refusal = NoRefusal>,
{
    let w = World::new();
    let (total, _) = merged(&w);
    assert_eq!(w.read(), (total, vec![]));
    let ran = Ran::default();
    let (home, maker, ids) = w.reopened::<P>();
    let pin = maker.pin().unwrap();
    assert_eq!(ran.persisted::<P, A>(&home, &pin, &ids), total);
    ran.take()
}

#[test]
fn a_revised_producer_or_program_reruns_what_an_older_one_adopted() {
    assert_eq!(after_reopening_as::<Mill, Area>(), NONE);
    let all = [0, 1, 2, TOTAL];
    assert_eq!(after_reopening_as::<RevisedMill, RevisedArea>(), all);
    assert_eq!(after_reopening_as::<NextMill, Area>(), all);
}
