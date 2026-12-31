//! A row that left stays unclaimed while a writer of its pool may still
//! run, and so does every row an authored brace ties to it: whether the
//! brace may go waits until both rows leave for good. A brace forbids the
//! peg it rests on to leave while the braced peg stands.
use super::*;
use worth_query_host::SnapshotRead;

/// Member 0's raise retires the peg name member 1's raise watches. Member 1
/// drops peg `q` and, once woken by the retirement, lays it again if
/// `relays`. Member 2's raise runs at that boundary, so `q` stays unclaimed.
/// Member 3, in another frame, drops peg `b`, on which `q` is braced.
fn braced(
    relays: bool,
) -> (
    Rig,
    Result<worth_query_host::Committed, worth_query_host::Error>,
) {
    let pegs = ["n:3=n0", "q:3=q0", "", "b:2=b0"];
    let rig = Rig::framed(&[0, 0, 0, 1], &["", "", "", ""], &pegs, &[]);
    let (n, q, b) = (rig.peg("n"), rig.peg("q"), rig.peg("b"));
    *rig.shared.watch.lock().unwrap() = Watch {
        raise: Some(Watched::Peg(rig.name_of(n))),
        relay: relays.then_some("q:3=q0"),
        ..Watch::default()
    };
    rig.brace(q, b);
    let edited = rig.edit(&[
        (0, Edit::Pegs("n:3!")),
        (1, Edit::Pegs("")),
        (2, Edit::Bias(1)),
        (3, Edit::Pegs("")),
    ]);
    (rig, edited)
}

#[test]
fn a_peg_braced_by_a_peg_that_returns_cannot_leave_from_under_it() {
    let (rig, refused) = braced(true);
    let refused = format!("{:?}", refused.unwrap_err());
    assert!(refused.contains("BlockedDelete"), "{refused}");
    let b = rig.peg("b");
    assert_eq!(
        rig.resolve(rig.name_of(b), NameSelection::Exact),
        ResolvedName::Exact(b.id())
    );
    // The brace still stands: the peg alone may not leave either.
    let alone = format!("{:?}", rig.edit(&[(3, Edit::Pegs(""))]).unwrap_err());
    assert!(alone.contains("BlockedDelete"), "{alone}");
}

#[test]
fn a_braced_peg_leaves_together_with_the_peg_braced_on_it() {
    let (rig, edited) = braced(false);
    edited.unwrap();
    let pin = rig.s.pin().unwrap();
    let left: Vec<_> = (pin.query(Pegs).unwrap().rows().iter())
        .map(|row| pin.row(row.id().unwrap()).unwrap().key.as_str().to_owned())
        .collect();
    assert_eq!(left, ["n"]);
}
