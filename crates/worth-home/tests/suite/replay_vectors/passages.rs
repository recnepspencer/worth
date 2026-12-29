//! An undo or a redo past two commits of one gesture.

use worth_authz::Ability;
use worth_id::ScopeKey;
use worth_relational::MAIN;

use super::super::field_merge_vectors::lean_vector;
use super::super::fixture::{home, text, NODE, NOTE, SCOPE};
use super::{admitted, code, entered, landed, moved, Movement, Stage, LEAN, SEALED};

/// Moves past two commits of one gesture, which took a row along `path`, for
/// an actor that may read the sealed partition and not write it.
fn passing(movement: Movement, path: [ScopeKey; 3]) -> u64 {
    let home = home();
    let mut row = None;
    landed(&home, |tx| {
        let created = tx.create(NODE, 0, path[0])?;
        row = Some(created);
        tx.put(created, NOTE, vec![text("0")])
    });
    let row = row.expect("a row");
    let mut commit = None;
    for (step, at) in [(1, path[1]), (2, path[2])] {
        commit = Some(landed(&home, |tx| {
            tx.set_undo_group(7);
            if tx.scope_of(row)? != Some(at) {
                tx.move_scope(row, at)?;
            }
            tx.put(row, NOTE, vec![text(&step.to_string())])
        }));
    }
    if movement == Movement::Redo {
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    }
    let stage = Stage {
        home,
        row,
        source: MAIN,
        commit: commit.expect("a commit"),
    };
    admitted(&stage, entered(&[Ability::Read]));
    code(MAIN, &moved(movement, &stage))
}

#[test]
fn a_rewind_is_held_to_every_commit_it_passes() {
    let passages = [
        [SCOPE, SCOPE, SCOPE],
        [SEALED, SCOPE, SCOPE],
        [SCOPE, SEALED, SCOPE],
        [SCOPE, SCOPE, SEALED],
    ];
    let answers: Vec<_> = [Movement::Undo, Movement::Redo]
        .into_iter()
        .flat_map(|movement| passages.map(|path| passing(movement, path)))
        .collect();
    assert_eq!(answers, lean_vector(LEAN, "passageVector"));
}
