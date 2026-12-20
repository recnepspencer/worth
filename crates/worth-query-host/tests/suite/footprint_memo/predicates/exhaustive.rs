//! Warm and cold checks use the same pre-edit evidence. Only the cold
//! demand writes the next persisted answer.
use super::*;
use worth_query_host::{ProduceError, SnapshotRead};

fn digits(r: &Confined<'_, Shop>) -> Result<u64, Error> {
    let mut result = 0;
    for row in r.query_all(Low { ceiling: 9 })? {
        result = result * 10 + row.value(Solid::HEIGHT)?.present().unwrap() as u64;
    }
    Ok(result)
}

fn demand(home: &Home<Shop>, reader: &Session<Shop>, persist: bool) -> (usize, u64) {
    let pin = reader.pin().unwrap();
    let reading = Reading::for_rows(b"digits", &[]).with_queries();
    let mut calls = 0;
    let run = |r: &Confined<'_, Shop>| {
        calls += 1;
        digits(r)
    };
    let value = if persist {
        home.produce_persisted::<Measure>(&pin, reading, run)
    } else {
        pin.produce::<Measure>(reading, run)
    };
    (calls, value.unwrap())
}

#[test]
fn third_page_changes_invalidate_resident_and_reopened_answers_but_private_rows_do_not() {
    let disk = RamDisk::new();
    let mut home = open(&disk);
    let writer = principal(&home, "writer", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(private),
    );
    edit(&home.session(writer).unwrap(), |d| {
        for z in [8, 1, 6, 2, 5] {
            d.insert(solid(0., z))?;
        }
        Ok(())
    });
    assert_eq!(
        demand(&home, &home.session(reader).unwrap(), true),
        (1, 12568)
    );
    let mut previous = 12568;
    let mut row = None;
    for (hidden, height, expected) in [
        (true, 3, 12568),
        (true, 4, 12568),
        (true, 0, 12568),
        (false, 7, 125678),
        (false, 9, 125689),
        (false, 0, 12568),
    ] {
        let session = home.session(reader).unwrap();
        // A persisted hit need not seed the resident tier.
        let _ = demand(&home, &session, false);
        assert_eq!(demand(&home, &session, false), (0, previous));
        let before = session.pin().unwrap();
        row = edit(&home.session(writer).unwrap(), |d| match row {
            None => {
                if hidden {
                    d.in_scope(private);
                }
                d.insert(solid(0., height)).map(Some)
            }
            Some(id) if height == 0 => d.delete(id).map(|()| None),
            Some(id) => d.set(id, Solid::HEIGHT, height).map(|()| Some(id)),
        });
        let outcome = (usize::from(!hidden), expected);
        assert_eq!(demand(&home, &session, false), outcome);
        let fresh = session.pin().unwrap().produce::<Measure>(
            Reading::for_rows(&[u8::try_from(height).unwrap(), u8::from(hidden)], &[])
                .with_queries(),
            digits,
        );
        assert_eq!(fresh.unwrap(), expected);
        assert_eq!(
            before.query_all(Low { ceiling: 9 }).unwrap().len(),
            previous.to_string().len()
        );
        drop(before);
        drop(session);
        home.close().unwrap();
        drop(home);
        home = open(&disk);
        let session = home.session(reader).unwrap();
        assert_eq!(demand(&home, &session, true), outcome);
        assert_eq!(demand(&home, &session, true), (0, expected));
        previous = expected;
    }
}

#[test]
fn callback_refusal_leaves_neither_parent_nor_child_in_either_cache() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "reader", EDITOR);
    let pin = home.session(who).unwrap().pin().unwrap();
    let parent = Reading::for_rows(b"parent", &[]);
    let child = Reading::for_rows(b"child", &[]);
    let warm = Reading::for_rows(b"warm", &[]);
    pin.produce::<Measure>(warm, |_| Ok(9)).unwrap();
    let before = home.media_counters();
    let failed = home.try_produce_persisted::<Measure, _>(&pin, parent, |r| {
        assert_eq!(r.try_produce::<Measure, ()>(child, |_| Ok(12)).unwrap(), 12);
        assert_eq!(
            r.try_produce::<Measure, ()>(warm, |_| panic!("lost hit"))
                .unwrap(),
            9
        );
        Err("invalid shape")
    });
    assert!(matches!(
        failed,
        Err(ProduceError::Callback("invalid shape"))
    ));
    assert_eq!(home.media_counters().since(&before).writes, 0);
    for reading in [parent, child] {
        let refused = pin.try_produce::<Measure, _>(reading, |_| Err(17));
        assert!(matches!(refused, Err(ProduceError::Callback(17))));
        assert_eq!(
            pin.try_produce::<Measure, ()>(reading, |_| Ok(42)).unwrap(),
            42
        );
    }
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    for reading in [parent, child, warm] {
        let answer = home.try_produce_persisted::<Measure, ()>(&pin, reading, |_| Ok(27));
        assert_eq!(answer.unwrap(), 27);
        assert_eq!(
            home.produce_persisted::<Measure>(&pin, reading, |_| panic!("lost hit"))
                .unwrap(),
            27
        );
    }
}

#[test]
fn translated_disclosure_denial_and_revoked_release_outrank_domain_refusals() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let visible = edit(&editor, |d| d.insert(solid(0., 1)));
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", editor.principal()),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let hidden = edit(&editor, |d| d.in_scope(private).insert(solid(0., 2)));
    let pin = reader.pin().unwrap();
    let denied =
        pin.try_produce::<Measure, &str>(Reading::for_rows(b"hidden", &[hidden.id()]), |r| {
            r.view(hidden).map_err(|_| "invalid shape")?;
            Ok(1)
        });
    assert!(matches!(denied, Err(ProduceError::Host(Error::NotFound(id))) if id == hidden.id()));
    let revoked = home.try_produce_persisted::<Measure, _>(
        &pin,
        Reading::for_rows(b"release", &[visible.id()]),
        |r| {
            assert!(r.exists(visible).unwrap());
            let g = home.governance();
            g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))
                .unwrap();
            Err("invalid shape")
        },
    );
    assert!(
        matches!(revoked, Err(ProduceError::Host(Error::ReleaseUnavailable))),
        "{revoked:?}"
    );
}

#[test]
fn a_preview_drains_the_settled_rows_without_publishing_its_reading() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let reading = Reading::for_rows(b"preview", &[]).with_queries();
    s.preview_act::<Edit, _, _>(
        s.principal(),
        None,
        |d| {
            for z in 1..=5 {
                d.insert(solid(0., z))?;
            }
            Ok(())
        },
        |(), preview| {
            assert_eq!(preview.query_all(Low { ceiling: 9 })?.len(), 5);
            assert_eq!(
                preview.try_produce::<Measure, _>(reading, digits).unwrap(),
                12345
            );
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .produce::<Measure>(reading, digits)
            .unwrap(),
        0
    );
}
