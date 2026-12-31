//! What a producer or the program computed before it was revised answers
//! nothing after.

use super::*;

/// What runs for the total under `P`, once `Mill` landed and adopted it.
fn after_reopening_as<P: Floor>() -> Vec<usize>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    let w = World::new();
    let (total, _) = merged(&w);
    assert_eq!(w.read(), (total, vec![]));
    let (again, ran) = w.reopened::<P>().read();
    assert_eq!(again, total);
    ran
}

#[test]
fn a_revised_producer_or_program_reruns_what_an_older_one_adopted() {
    assert_eq!(after_reopening_as::<Mill>(), NONE);
    let all = [0, 1, 2, TOTAL];
    assert_eq!(after_reopening_as::<RevisedMill>(), all);
    assert_eq!(after_reopening_as::<NextMill>(), all);
}
