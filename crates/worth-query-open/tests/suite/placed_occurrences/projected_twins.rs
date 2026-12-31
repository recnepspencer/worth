//! S8 across the owners: worlds alike in every public projection answer
//! alike, whatever the other owner keeps to itself. A designer never learns
//! the library's recipes from a placed row, a summary or a refusal, and a
//! librarian never learns whose occurrences refused its edit.

use super::*;
use worth_query_host::SnapshotRead;

/// What a designer sees of its placed occurrence, and of each library row
/// behind it, in a library keeping `recipe` for both parts.
fn designers_world(recipe: u64) -> Vec<String> {
    let home = open(&RamDisk::new());
    let s = engineer(&home);
    let designer = member(&home, "designer", &[SCOPE]);
    let assembly = assembly(&s);
    let (bolt, plate, first, second) = edit(&s, |w| {
        let (bolt, plate) = (define(w, Some(2))?, define(w, Some(1))?);
        w.set(bolt, Definition::RECIPE, recipe)?;
        w.set(plate, Definition::RECIPE, recipe)?;
        let first = instantiate(w, assembly, 1, bolt)?;
        Ok((bolt, plate, first, instantiate(w, assembly, 2, plate)?))
    })
    .unwrap();
    let state = |part| {
        let pin = s.pin().unwrap();
        let states = pin.neighbors_in::<StateOf>(part, 2).unwrap();
        let state = states.rows().next().unwrap().id().unwrap();
        assert_eq!(pin.view(state).unwrap().derivation, recipe);
        state
    };
    let mut seen = Vec::new();
    let mut observe = |s: &Session<Fleet>| {
        let pin = s.pin().unwrap();
        for occurrence in [first, second] {
            seen.push(format!("{:?}", pin.output::<Place>(occurrence)));
            let row = pin.view(occurrence).map(|v| (v.number, v.x, v.released));
            seen.push(format!("{row:?}"));
        }
        for part in [bolt, plate] {
            seen.push(format!("{:?}", pin.output::<Solve>(part)));
            let row = pin.view(part).map(|v| (v.size, v.recipe));
            seen.push(format!("{row:?}"));
            let row = pin.view(state(part)).map(|v| (v.ready, v.derivation));
            seen.push(format!("{row:?}"));
        }
        let probe = IndexProbe::overlapping(cube(0.0, 500.0)).unwrap();
        seen.push(format!("{:?}", pin.probe::<Volumes>(&probe)));
    };
    observe(&designer);
    // The gate names the designer's own row and the projection it follows.
    let refused = edit(&designer, |w| w.set(second, Occurrence::RELEASED, true)).unwrap_err();
    assert_eq!(refused.spec().gate_subject, Some(second.id()));
    let refused = format!("{refused:?} {refused} {:?}", refused.spec());
    let unwritable = resize(&designer, bolt, None).unwrap_err();
    edit(&designer, |w| w.set(first, Occurrence::RELEASED, true)).unwrap();
    resize(&s, bolt, Some(4)).unwrap();
    observe(&designer);
    seen.push(refused);
    seen.push(format!("{unwritable:?}"));
    seen
}

#[test]
fn a_designer_sees_one_world_whatever_the_recipes_are() {
    let (low, high) = (designers_world(11), designers_world(9_876_543));
    assert_eq!(low, high);
    assert!(high.iter().all(|answer| !answer.contains("9876543")));
}

/// How a librarian's edits are refused beside `designs` released
/// occurrences of its part, each at an `x` of its own.
fn librarians_world(designs: u64, x: i64) -> Vec<String> {
    let home = open(&RamDisk::new());
    let s = engineer(&home);
    let librarian = member(&home, "librarian", &[LIBRARY]);
    let part = edit(&s, |w| define(w, Some(2))).unwrap();
    let assembly = assembly(&s);
    edit(&s, |w| {
        for number in 1..=designs {
            let occurrence = instantiate(w, assembly, number, part)?;
            w.set(occurrence, Occurrence::X, x)?;
            w.set(occurrence, Occurrence::RELEASED, true)?;
        }
        Ok(())
    })
    .unwrap();
    let before = librarian.pin().unwrap().commit();
    let seen = [Some(1), None].map(|size| {
        let refused = resize(&librarian, part, size).unwrap_err();
        assert!(
            matches!(refused, ref e if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{refused:?}"
        );
        assert_eq!(refused.gate(), None);
        format!("{refused:?} {refused} {:?}", refused.spec())
    });
    assert_eq!(librarian.pin().unwrap().commit(), before);
    resize(&librarian, part, Some(3)).unwrap();
    seen.to_vec()
}

#[test]
fn a_librarian_learns_nothing_of_the_occurrences_refusing_its_edit() {
    let worlds = [librarians_world(1, 5), librarians_world(4, 86_420)];
    assert_eq!(worlds[0], worlds[1]);
    // Refused by one hidden row alike, the two edits cannot be told apart.
    assert_eq!(worlds[0][0], worlds[0][1]);
    assert!(!worlds[1][0].contains("unready") && !worlds[1][0].contains("86420"));
}
