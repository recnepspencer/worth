//! Warm and cold checks use the same pre-edit evidence. Only the cold
//! demand writes the next persisted answer.
use super::*;
use crate::suite::fixture::TurnedDown;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::NoRefusal;
use worth_query_host::{Demanded, SnapshotRead, Work};

fn digits(r: &Confined<'_, Shop>, _: &Work) -> Result<u64, Demanded<NoRefusal>> {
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
    let run = |r: &Confined<'_, Shop>, work: &Work| {
        calls += 1;
        digits(r, work)
    };
    let value = if persist {
        home.save::<Measure>(&pin, reading, run)
    } else {
        pin.ask_once::<Measure>(reading, run)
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
        let fresh = session.pin().unwrap().ask_once::<Measure>(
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
    let grandchild = Reading::for_rows(b"grandchild", &[]);
    let warm = Reading::for_rows(b"warm", &[]);
    pin.ask_once::<Measure>(warm, |_, _| Ok(9)).unwrap();
    let before = home.media_counters();
    let failed = home.persist::<Appraise>(&pin, parent, |r, _| {
        assert_eq!(r.produce::<Appraise>(child, |_, _| Ok(12)).unwrap(), 12);
        let ordinary = r.produce::<Measure>(Reading::for_rows(b"ordinary", &[]), |c, _| {
            c.produce::<Measure>(grandchild, |_, _| Ok(13))
        });
        assert_eq!(ordinary.unwrap(), 13);
        assert_eq!(
            r.produce::<Measure>(warm, |_, _| panic!("lost hit"))
                .unwrap(),
            9
        );
        Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
    });
    assert!(matches!(
        failed,
        Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
    ));
    assert_eq!(home.media_counters().since(&before).writes, 0);
    for reading in [parent, child, grandchild] {
        let refusal = TurnedDown::Because { code: 17 };
        let refused =
            pin.demand::<Appraise>(reading, |_, _| Err(Demanded::Refused(refusal.clone())));
        assert!(matches!(refused, Err(Demanded::Refused(seen)) if seen == refusal));
        let answered = pin.demand::<Appraise>(reading, |_, _| Ok(42));
        assert_eq!(answered.unwrap(), 42, "no refusal was kept");
        assert_eq!(pin.ask_once::<Measure>(reading, |_, _| Ok(43)).unwrap(), 43);
    }
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    for reading in [parent, child, grandchild, warm] {
        let answer = home.persist::<Measure>(&pin, reading, |_, _| Ok(27));
        assert_eq!(answer.unwrap(), 27);
        assert_eq!(
            home.save::<Measure>(&pin, reading, |_, _| panic!("lost hit"))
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
    let denied = pin.demand::<Appraise>(Reading::for_rows(b"hidden", &[hidden.id()]), |r, _| {
        r.view(hidden)
            .map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))?;
        Ok(1)
    });
    assert!(matches!(denied, Err(Demanded::Host(Error::NotFound(id))) if id == hidden.id()));
    let revoked = home.persist::<Appraise>(
        &pin,
        Reading::for_rows(b"release", &[visible.id()]),
        |r, _| {
            assert!(r.exists(visible).unwrap());
            let g = home.governance();
            g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))
                .unwrap();
            Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
        },
    );
    assert!(
        matches!(revoked, Err(Demanded::Host(Error::ReleaseUnavailable))),
        "{revoked:?}"
    );
}

#[test]
fn a_preview_drains_the_settled_rows_without_publishing_its_reading() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let reading = Reading::for_rows(b"preview", &[]).with_queries();
    let parent = Reading::for_rows(b"preview-parent", &[]);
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
                preview
                    .ask_once::<Measure>(parent, |p, _| p.produce::<Measure>(reading, digits))
                    .unwrap(),
                12345
            );
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(
        s.pin()
            .unwrap()
            .ask_once::<Measure>(reading, digits)
            .unwrap(),
        0
    );
}

#[test]
fn ordinary_child_handles_missing_rows_equally_on_miss_resident_hit_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let missing = edit(&editor, |d| d.insert(solid(0., 1)));
    edit(&editor, |d| d.delete(missing));
    let ids = [missing.id()];
    let child = Reading::for_rows(b"optional", &ids);
    let optional = |r: &Confined<'_, Shop>, _: &Work| match r.view(missing) {
        Err(Error::NotFound(_)) => Ok(0),
        Err(other) => Err(other.into()),
        Ok(_) => Ok(1),
    };
    let check = |home: &Home<Shop>, key: &[u8], expected_calls| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let mut calls = 0;
        let result = home.persist::<Appraise>(&pin, Reading::for_rows(key, &[]), |p, _| {
            let child = p.produce::<Measure>(child, |r, work| {
                calls += 1;
                optional(r, work)
            });
            child.map_err(Demanded::widen)
        });
        assert!(matches!(result, Ok(0)), "{result:?}");
        assert_eq!(calls, expected_calls);
    };
    check(&home, b"cold", 1);
    let pin = editor.pin().unwrap();
    assert_eq!(pin.ask_once::<Measure>(child, optional).unwrap(), 0);
    check(&home, b"warm", 0);
    let escaped = pin.demand::<Appraise>(Reading::for_rows(b"required", &[]), |p, _| {
        p.produce::<Measure>(Reading::for_rows(b"strict", &ids), |r, _| {
            r.view(missing)?;
            Ok(1)
        })
        .map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))
    });
    assert!(matches!(escaped, Err(Demanded::Host(Error::NotFound(id))) if id == missing.id()));
    home.save::<Measure>(&pin, child, |_, _| panic!("lost resident child"))
        .unwrap();
    drop((pin, editor));
    home.close().unwrap();
    drop(home);
    check(&open(&disk), b"reopened", 0);
}

#[test]
fn exhaustive_order_matches_authenticated_pages_with_ties_and_hidden_rows() {
    let home = open(&RamDisk::new());
    let writer = principal(&home, "writer", EDITOR);
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let hidden = edit(&home.session(writer).unwrap(), |d| {
        for z in [4, 2, 2, 1, 2, 9, 3, 3] {
            d.insert(solid(0., z))?;
        }
        d.in_scope(private).insert(solid(0., 2))
    });
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let pin = reader.pin().unwrap();
    let query = || Low { ceiling: 4 };
    let mut page = pin.query(query()).unwrap();
    let mut paged = Vec::new();
    loop {
        paged.extend(page.rows().iter().cloned());
        let Some(next) = page.next() else { break };
        page = pin.query_after(query(), next).unwrap();
    }
    let all = pin.query_all(query()).unwrap();
    assert_eq!(all.len(), 7);
    assert_eq!(paged.len(), all.len());
    for (a, b) in all.iter().zip(paged) {
        assert_ne!(a.entity(), hidden.id());
        assert_eq!(a.entity(), b.entity());
        assert!(a.fields().eq(b.fields()));
    }
}

#[test]
fn a_page_projects_only_its_rows_and_an_exhaustive_query_each_candidate_once() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    edit(&editor, |d| {
        for z in (1..=400).rev() {
            d.insert(solid(0., z))?;
        }
        Ok(())
    });
    let pin = editor.pin().unwrap();
    let query = || Low { ceiling: 400 };
    assert_eq!(pin.query(query()).unwrap().rows().len(), 2);
    let one_page = pin.rows_projected();
    assert_eq!(one_page, 3, "the page's two rows and the one after them");
    assert_eq!(pin.query_all(query()).unwrap().len(), 400);
    assert_eq!(pin.rows_projected() - one_page, 400);
}
