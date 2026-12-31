//! Warm and cold checks use the same pre-edit evidence. Only the cold
//! demand writes the next persisted answer.
use super::shop::Appraising;
use super::*;
use worth_query_decl::Answer::{Answered, Declined};
use worth_query_host::SnapshotRead;
use worth_query_ops::PinnedSnapshotOpsExt;

const DOWN: TurnedDown = TurnedDown::Because { code: 1 };

/// How often the digits were read for this demand, and what they are.
fn demand(home: &Home<Shop>, reader: &Session<Shop>, persist: bool) -> (u64, u64) {
    let pin = reader.pin().unwrap();
    if persist {
        return saved(home, &pin, Look::Digits);
    }
    let ask = || pin.once::<Measure>(Look::Digits).unwrap();
    let (answer, ran) = runs::<_, Measure, _>(home, &pin, ask);
    (ran, answer)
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
    edit(
        &home.session(writer).unwrap(),
        [8, 1, 6, 2, 5]
            .into_iter()
            .map(|height| ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height,
            })
            .collect(),
    );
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
        row = match row {
            None => Some(
                edit(
                    &home.session(writer).unwrap(),
                    vec![ShopOp::InsertSolid {
                        scope_raw: hidden.then_some(private.get()),
                        x_tenths: 0,
                        height,
                    }],
                )
                .solids[0],
            ),
            Some(id) if height == 0 => {
                edit(
                    &home.session(writer).unwrap(),
                    vec![ShopOp::DeleteSolid { solid: id }],
                );
                None
            }
            Some(id) => {
                edit(
                    &home.session(writer).unwrap(),
                    vec![ShopOp::SetSolidHeight {
                        scope_raw: None,
                        solid: id,
                        height,
                    }],
                );
                Some(id)
            }
        };
        let outcome = (u64::from(!hidden), expected);
        assert_eq!(demand(&home, &session, false), outcome);
        let tag = 1 + 2 * u8::try_from(height).unwrap() + u8::from(hidden);
        let fresh = session
            .pin()
            .unwrap()
            .once::<Measure>(Look::Digits.tagged(tag));
        assert_eq!(fresh.unwrap(), expected);
        assert_eq!(
            before
                .query_with(Low { ceiling: 9 }, worth_query_host::QueryOptions::All)
                .unwrap()
                .into_rows()
                .len(),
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
fn a_decline_after_a_warm_and_a_cold_answer_is_kept_with_both() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "reader", EDITOR);
    let pin = home.session(who).unwrap().pin().unwrap();
    let leaf = |n| Measuring::from(Look::Constant(n));
    let warm = leaf(9);
    let ordinary = Measuring::from(Look::Through(packed(&leaf(13))));
    let asked = Appraising::Declined(1, vec![packed(&ordinary), packed(&warm)]);
    pin.once::<Measure>(warm.clone()).unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let save = || home.persist::<Appraise>(&pin, &asked).unwrap();
    assert_eq!(
        runs::<_, Measure, _>(&home, &pin, save),
        (Declined(DOWN), 2)
    );
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .writes
            > 0
    );
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    let kept = || pin.demand::<Appraise>(&asked).unwrap();
    assert_eq!(
        runs::<_, Appraise, _>(&home, &pin, kept),
        (Declined(DOWN), 0)
    );
    for (asked, expected) in [(ordinary, 13), (leaf(13), 13), (warm, 9)] {
        let kept = || pin.once::<Measure>(asked).unwrap();
        assert_eq!(runs::<_, Measure, _>(&home, &pin, kept), (expected, 0));
    }
}

#[test]
fn translated_disclosure_denial_and_revoked_release_outrank_domain_refusals() {
    let (home, watch) = watched(&RamDisk::new(), config());
    let editor = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let visible = edit(
        &editor,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 0,
            height: 1,
        }],
    )
    .solids[0];
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", editor.principal()),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let hidden = edit(
        &editor,
        vec![ShopOp::InsertSolid {
            scope_raw: Some(private.get()),
            x_tenths: 0,
            height: 2,
        }],
    )
    .solids[0];
    let pin = reader.pin().unwrap();
    let denied = pin.demand::<Appraise>(&Appraising::Shown(hidden));
    assert!(
        matches!(denied, Err(ref __e) if __e.not_found() == Some(hidden.id())),
        "{denied:?}"
    );
    let revoked = watch.hold.during(
        || home.persist::<Appraise>(&pin, &Appraising::Found(visible)),
        || {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"reader"),
                )
            })
            .unwrap();
        },
    );
    assert!(
        matches!(revoked, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{revoked:?}"
    );
}

#[test]
fn a_preview_drains_the_settled_rows_without_publishing_its_reading() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let digits = || Measuring::from(Look::Digits);
    s.preview(
        worth_query_host::Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(
                (1..=5)
                    .map(|height| ShopOp::InsertSolid {
                        scope_raw: None,
                        x_tenths: 0,
                        height,
                    })
                    .collect(),
            )
            .unwrap(),
        }),
        |_, preview| {
            assert_eq!(
                preview
                    .query_with(Low { ceiling: 9 }, worth_query_host::QueryOptions::All)?
                    .into_rows()
                    .len(),
                5
            );
            let through = Look::Through(packed(&digits()));
            assert_eq!(preview.once::<Measure>(through)?, 12345);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert_eq!(s.pin().unwrap().once::<Measure>(digits()).unwrap(), 0);
}

#[test]
fn ordinary_child_handles_missing_rows_equally_on_miss_resident_hit_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let missing = edit(
        &editor,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 0,
            height: 1,
        }],
    )
    .solids[0];
    edit(&editor, vec![ShopOp::DeleteSolid { solid: missing }]);
    let optional = Measuring::from(Look::Optional(missing));
    let check = |home: &Home<Shop>, tag, expected_runs| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let parent = Appraising::Sum(vec![packed(&optional)], tag);
        let save = || home.persist::<Appraise>(&pin, &parent).unwrap();
        let saved = runs::<_, Measure, _>(home, &pin, save);
        assert_eq!(saved, (Answered(0), expected_runs));
    };
    check(&home, 0, 1);
    let pin = editor.pin().unwrap();
    assert_eq!(pin.once::<Measure>(optional.clone()).unwrap(), 0);
    check(&home, 1, 0);
    let strict = Measuring::from(Look::Strict(missing));
    let escaped = pin.demand::<Appraise>(&Appraising::Unless(packed(&strict)));
    assert!(matches!(escaped, Err(ref __e) if __e.not_found() == Some(missing.id())));
    assert_eq!(saved(&home, &pin, Look::Optional(missing)), (0, 0));
    drop((pin, editor));
    home.close().unwrap();
    drop(home);
    check(&open(&disk), 2, 0);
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
    let mut ops: Vec<_> = [4, 2, 2, 1, 2, 9, 3, 3]
        .into_iter()
        .map(|height| ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 0,
            height,
        })
        .collect();
    ops.push(ShopOp::InsertSolid {
        scope_raw: Some(private.get()),
        x_tenths: 0,
        height: 2,
    });
    let hidden = *edit(&home.session(writer).unwrap(), ops)
        .solids
        .last()
        .unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let pin = reader.pin().unwrap();
    let query = || Low { ceiling: 4 };
    let mut page = pin.query(query()).unwrap();
    let mut paged = Vec::new();
    loop {
        paged.extend(page.rows().iter().cloned());
        let Some(next) = page.next() else { break };
        page = pin
            .query_with(query(), worth_query_host::QueryOptions::After(next))
            .unwrap();
    }
    let all = pin
        .query_with(query(), worth_query_host::QueryOptions::All)
        .unwrap()
        .into_rows();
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
    edit(
        &editor,
        (1..=400)
            .rev()
            .map(|height| ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height,
            })
            .collect(),
    );
    let pin = editor.pin().unwrap();
    let query = || Low { ceiling: 400 };
    assert_eq!(pin.query(query()).unwrap().rows().len(), 2);
    let one_page = pin.rows_projected();
    assert_eq!(one_page, 3, "the page's two rows and the one after them");
    assert_eq!(
        pin.query_with(query(), worth_query_host::QueryOptions::All)
            .unwrap()
            .into_rows()
            .len(),
        400
    );
    assert_eq!(pin.rows_projected() - one_page, 400);
}
