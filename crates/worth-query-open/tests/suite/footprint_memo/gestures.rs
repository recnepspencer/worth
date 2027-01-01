use super::*;
use crate::suite::fixture::Counting;
use crate::suite::fixture::VIEWER;
use crate::suite::one_job::{runs, SaveOnce};
use worth_query_open::{RamDisk, RamMedia};

const WARM: u32 = 0;
const COLD: u32 = 1;
const OPEN: u32 = 2;
const GONE: u32 = 3;

/// The saved answer to `count`, and whether its recipe ran for it.
fn saved(home: &Home<Cad>, pin: &PinnedSnapshot<Cad>, count: Counting) -> (u64, bool) {
    let ask = || home.save::<PartCount>(pin, count.clone()).unwrap();
    let (value, ran) = runs::<_, PartCount, _>(home, pin, ask);
    (value, ran > 0)
}

/// Different tags are different questions of the same row.
fn persisted_x(
    home: &Home<Cad>,
    pin: &PinnedSnapshot<Cad>,
    id: EntityRef<Part>,
    tag: u32,
) -> (u64, bool) {
    saved(home, pin, Count::X(id).tagged(tag))
}

#[test]
fn adopted_readings_are_durable_before_the_first_parent_read() {
    let disk = RamDisk::new();
    let open = || open_on(RamMedia::new(&disk), config());
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let id = parts(&editor, 1)[0];
    let drag = editor.begin_gesture().unwrap();
    // A later frame replaces this slot before adoption.
    assert_eq!(
        persisted_x(&home, &drag.pin().unwrap(), id, WARM),
        (0, true)
    );
    drag.act(Run::fresh(crate::suite::fixture::EditCad {
        batch: crate::suite::fixture::CadOps {
            ops: vec![crate::suite::fixture::CadOp::SetPartX { part: id, x: 42 }],
        },
    }))
    .unwrap();
    assert_eq!(
        persisted_x(&home, &drag.pin().unwrap(), id, WARM),
        (42, true)
    );
    let branch_pin = editor
        .pin_at(worth_query_host::PinTarget::Branch(
            drag.current_branch().unwrap(),
        ))
        .unwrap();
    assert_eq!(persisted_x(&home, &branch_pin, id, COLD), (42, true));
    drop(branch_pin);
    drag.adopt(Some("Move part")).unwrap();
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, WARM),
        (42, false)
    );
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open();
    let editor = home.session(who).unwrap();
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, COLD),
        (42, false)
    );
}

#[test]
fn open_and_cancelled_gestures_never_supply_the_parent_even_at_the_same_commit() {
    let (home, editor) = editor_home();
    let id = parts(&editor, 1)[0];
    let drag = editor.begin_gesture().unwrap();
    for key in [OPEN, GONE] {
        assert_eq!(persisted_x(&home, &drag.pin().unwrap(), id, key), (0, true));
    }
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, OPEN),
        (0, true)
    );
    drag.cancel().unwrap();
    editor.begin_gesture().unwrap().adopt(None).unwrap();
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, GONE),
        (0, true)
    );
}

#[test]
fn adoption_compares_inputs_changed_on_the_parent_and_on_the_gesture() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 2);
    let drag = editor.begin_gesture().unwrap();
    let _who = editor.principal();
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(
            persisted_x(&home, &drag.pin().unwrap(), *id, WARM),
            (i as u64, true)
        );
    }
    editor
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::SetPartX {
                    part: ids[0],
                    x: 12,
                }],
            },
        }))
        .unwrap();
    drag.act(Run::fresh(crate::suite::fixture::EditCad {
        batch: crate::suite::fixture::CadOps {
            ops: vec![crate::suite::fixture::CadOp::SetPartX {
                part: ids[1],
                x: 34,
            }],
        },
    }))
    .unwrap();
    drag.adopt(None).unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(persisted_x(&home, &pin, ids[0], WARM), (12, true));
    assert_eq!(persisted_x(&home, &pin, ids[1], WARM), (34, true));
}

#[test]
fn adopted_sensitive_observations_stay_with_the_cleared_reader() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let id = parts(&editor, 1)[0];
    let cost = |pin: &PinnedSnapshot<Cad>| saved(&home, pin, Count::Cost(id).into());
    let drag = editor.begin_gesture().unwrap();
    drag.act(Run::fresh(crate::suite::fixture::EditCad {
        batch: crate::suite::fixture::CadOps {
            ops: vec![crate::suite::fixture::CadOp::SetPartCost {
                part: id,
                cost: 987,
            }],
        },
    }))
    .unwrap();
    assert_eq!(cost(&drag.pin().unwrap()), (987, true));
    drag.adopt(None).unwrap();
    assert_eq!(cost(&viewer.pin().unwrap()), (0, true));
    assert_eq!(cost(&editor.pin().unwrap()), (987, false));
}

#[test]
fn a_grant_revoked_before_adoption_cannot_release_the_readers_prior_answer() {
    use crate::suite::fixture::SCOPE;
    use worth_query_host::GrantTarget;

    let (home, editor) = editor_home();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let id = parts(&editor, 1)[0];
    let drag = editor.begin_gesture().unwrap();
    let seen = |pin: &PinnedSnapshot<Cad>| saved(&home, pin, Count::Exists(id).into());
    assert_eq!(
        seen(
            &reader
                .pin_at(worth_query_host::PinTarget::Branch(
                    drag.current_branch().unwrap()
                ))
                .unwrap()
        ),
        (1, true)
    );
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"reader"),
        )
    })
    .unwrap();
    drag.adopt(None).unwrap();
    assert_eq!(seen(&reader.pin().unwrap()), (0, true));
}

#[test]
fn adoption_saves_an_answer_with_what_it_was_given() {
    let (home, editor) = editor_home();
    let id = parts(&editor, 1)[0];
    let drag = editor.begin_gesture().unwrap();
    drag.act(Run::fresh(crate::suite::fixture::EditCad {
        batch: crate::suite::fixture::CadOps {
            ops: vec![crate::suite::fixture::CadOp::SetPartX { part: id, x: 21 }],
        },
    }))
    .unwrap();
    let twice = Count::sum(&[Count::X(id).tagged(WARM), Count::X(id).tagged(COLD)]);
    let on = drag.pin().unwrap();
    assert_eq!(home.save::<PartCount>(&on, twice.clone()).unwrap(), 42);
    drag.adopt(None).unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(persisted_x(&home, &pin, id, WARM), (21, false));
    assert_eq!(saved(&home, &pin, twice.into()), (42, false));
}

#[test]
fn inherited_access_must_still_reach_the_document_at_adoption() {
    use crate::suite::fixture::{Drive, SeenSize};
    use crate::suite::posture_isolation::{drive, refile};
    for moved in [false, true] {
        let (home, editor, reader, (first, second, doc)) = drive();
        let drag = editor.begin_gesture().unwrap();
        drag.act(Run::fresh(crate::suite::fixture::SetDocSize {
            doc,
            size: 99,
        }))
        .unwrap();
        let size = |pin: &PinnedSnapshot<Drive>| {
            let ask = || home.save::<SeenSize>(pin, doc).unwrap();
            let (size, ran) = runs::<_, SeenSize, _>(&home, pin, ask);
            (size, ran > 0)
        };
        assert_eq!(
            size(
                &reader
                    .pin_at(worth_query_host::PinTarget::Branch(
                        drag.current_branch().unwrap()
                    ))
                    .unwrap()
            ),
            (99, true)
        );
        if moved {
            refile(&editor, doc, (first, second));
        }
        drag.adopt(None).unwrap();
        assert_eq!(
            size(&reader.pin().unwrap()),
            if moved { (-1, true) } else { (99, false) }
        );
    }
}
