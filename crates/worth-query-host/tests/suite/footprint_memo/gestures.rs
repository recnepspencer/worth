use super::*;
use crate::suite::fixture::VIEWER;
use worth_query_host::{RamDisk, RamMedia};

fn persisted_x(
    home: &Home<Cad>,
    pin: &PinnedSnapshot<Cad>,
    id: EntityRef<Part>,
    key: &[u8],
) -> (u64, bool) {
    let mut ran = false;
    let value = home
        .produce_persisted::<PartCount>(pin, Reading::for_rows(key, &[id.id()]), |reads| {
            ran = true;
            Ok(reads.view(id)?.x as u64)
        })
        .unwrap();
    (value, ran)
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
        persisted_x(&home, &drag.pin().unwrap(), id, b"warm"),
        (0, true)
    );
    drag.act::<Edit, _>(Run::Fresh, who, None, |w| w.set(id, Part::X, 42))
        .unwrap();
    assert_eq!(
        persisted_x(&home, &drag.pin().unwrap(), id, b"warm"),
        (42, true)
    );
    let branch_pin = editor.pin_branch(drag.branch()).unwrap();
    assert_eq!(persisted_x(&home, &branch_pin, id, b"cold"), (42, true));
    drop(branch_pin);
    drag.adopt_with_summary("Move part").unwrap();
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, b"warm"),
        (42, false)
    );
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open();
    let editor = home.session(who).unwrap();
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, b"cold"),
        (42, false)
    );
}

#[test]
fn open_and_cancelled_gestures_never_supply_the_parent_even_at_the_same_commit() {
    let (home, editor) = editor_home();
    let id = parts(&editor, 1)[0];
    let drag = editor.begin_gesture().unwrap();
    for key in [b"open", b"gone"] {
        assert_eq!(persisted_x(&home, &drag.pin().unwrap(), id, key), (0, true));
    }
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, b"open"),
        (0, true)
    );
    drag.cancel().unwrap();
    editor.begin_gesture().unwrap().adopt().unwrap();
    assert_eq!(
        persisted_x(&home, &editor.pin().unwrap(), id, b"gone"),
        (0, true)
    );
}

#[test]
fn adoption_compares_inputs_changed_on_the_parent_and_on_the_gesture() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 2);
    let drag = editor.begin_gesture().unwrap();
    let who = editor.principal();
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(
            persisted_x(&home, &drag.pin().unwrap(), *id, b"x"),
            (i as u64, true)
        );
    }
    editor
        .act::<Edit, _>(Run::Fresh, who, None, |w| w.set(ids[0], Part::X, 12))
        .unwrap();
    drag.act::<Edit, _>(Run::Fresh, who, None, |w| w.set(ids[1], Part::X, 34))
        .unwrap();
    drag.adopt().unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(persisted_x(&home, &pin, ids[0], b"x"), (12, true));
    assert_eq!(persisted_x(&home, &pin, ids[1], b"x"), (34, true));
}

#[test]
fn adopted_sensitive_observations_stay_with_the_cleared_reader() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let id = parts(&editor, 1)[0];
    let cost = |pin: &PinnedSnapshot<Cad>| {
        let mut ran = false;
        let value = home
            .produce_persisted::<PartCount>(pin, Reading::for_rows(b"cost", &[id.id()]), |reads| {
                ran = true;
                Ok(reads.field(id, Part::COST)?.present().unwrap_or_default() as u64)
            })
            .unwrap();
        (value, ran)
    };
    let drag = editor.begin_gesture().unwrap();
    drag.act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
        w.set(id, Part::COST, 987)
    })
    .unwrap();
    assert_eq!(cost(&drag.pin().unwrap()), (987, true));
    drag.adopt().unwrap();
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
    let seen = |pin: &PinnedSnapshot<Cad>| {
        let mut ran = false;
        let result = home
            .produce_persisted::<PartCount>(pin, Reading::for_rows(b"seen", &[id.id()]), |reads| {
                ran = true;
                Ok(u64::from(reads.exists(id)?))
            })
            .unwrap();
        (result, ran)
    };
    assert_eq!(seen(&reader.pin_branch(drag.branch()).unwrap()), (1, true));
    let gov = home.governance();
    gov.revoke(GrantTarget::Scope(SCOPE), gov.grant_id(b"reader"))
        .unwrap();
    drag.adopt().unwrap();
    assert_eq!(seen(&reader.pin().unwrap()), (0, true));
}

#[test]
fn adoption_saves_a_nested_reading_with_its_child() {
    let (home, editor) = editor_home();
    let id = parts(&editor, 1)[0];
    let drag = editor.begin_gesture().unwrap();
    drag.act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
        w.set(id, Part::X, 21)
    })
    .unwrap();
    let twice = Reading::for_rows(b"twice", &[]);
    let result = home
        .produce_persisted::<PartCount>(&drag.pin().unwrap(), twice, |reads| {
            let x = reads
                .produce::<PartCount, _, _>(Reading::for_rows(b"x", &[id.id()]), |child| {
                    Ok(child.view(id)?.x as u64)
                })?;
            Ok(x * 2)
        })
        .unwrap();
    assert_eq!(result, 42);
    drag.adopt().unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(persisted_x(&home, &pin, id, b"x"), (21, false));
    assert_eq!(
        home.produce_persisted::<PartCount>(&pin, twice, |_| panic!("recomputed parent"))
            .unwrap(),
        42
    );
}

#[test]
fn inherited_access_must_still_reach_the_document_at_adoption() {
    use crate::suite::fixture::{Doc, Drive, DriveEdit, SeenSize};
    use crate::suite::posture_isolation::{drive, refile};
    for moved in [false, true] {
        let (home, editor, reader, (first, second, doc)) = drive();
        let drag = editor.begin_gesture().unwrap();
        drag.act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(doc, Doc::SIZE, 99)
        })
        .unwrap();
        let size = |pin: &PinnedSnapshot<Drive>| {
            let mut ran = false;
            let result = home
                .produce_persisted::<SeenSize>(
                    pin,
                    Reading::for_rows(b"size", &[doc.id()]),
                    |reads| {
                        ran = true;
                        Ok(reads.get(doc)?.map_or(-1, |row| row.size))
                    },
                )
                .unwrap();
            (result, ran)
        };
        assert_eq!(size(&reader.pin_branch(drag.branch()).unwrap()), (99, true));
        if moved {
            refile(&editor, doc, (first, second));
        }
        drag.adopt().unwrap();
        assert_eq!(
            size(&reader.pin().unwrap()),
            if moved { (-1, true) } else { (99, false) }
        );
    }
}
