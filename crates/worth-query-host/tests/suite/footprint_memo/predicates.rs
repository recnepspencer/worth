//! The same edits cross the spatial boundary and the second page of an
//! ordered query. Only the query sees the two fixed rows on page one.
use crate::suite::fixture::{config, grant, principal, TurnedDown, EDITOR, SCOPE, VIEWER};
use crate::suite::lean_vectors::{definition, items, numbers, vector};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NoRefusal, RebacPolicy, SpatialBox, WorthAction,
    WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Confined, Demanded, Draft, Error, GrantTarget, Home, IndexProbe, QueryPlan, RamDisk,
    RamMedia, Reading, Run, ScopeKey, Session, Work,
};

#[derive(WorthSchema)]
#[worth(entity = "shop.solid")]
pub struct Solid {
    #[worth(sensitive)]
    area: SpatialBox<3>,
    height: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "shop.note")]
pub struct Note {
    number: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "shop.area", on = Solid, spatial(area))]
pub struct Areas;

#[derive(WorthManagedIndex)]
#[worth(index = "shop.height", on = Solid, ordered(height))]
pub struct Heights;

#[derive(WorthQuery)]
#[worth(query = "shop.low", from = Solid, public, order_by(height), select(height), limit = 2)]
pub struct Low {
    #[worth(on = height, cmp = "<=")]
    ceiling: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "shop.measure", evaluation = fresh, output = u64, reads(Solid::AREA))]
pub struct Measure;

/// A measure that may be declined.
#[derive(WorthProducer)]
#[worth(producer = "shop.appraise", evaluation = fresh, output = u64, refusal = TurnedDown, reads(Solid::AREA))]
pub struct Appraise;

#[derive(WorthProducer)]
#[worth(producer = "shop.height_only", evaluation = fresh, output = u64, memo(Solid::HEIGHT), reads(Solid::HEIGHT))]
pub struct OnlyHeight;

#[derive(WorthAction)]
#[worth(action = "shop.edit", writes(Solid, Note))]
pub struct Edit {}

worth_program! {
    pub struct Shop;
    name: "shop",
    entities: [Solid, Note],
    indexes: [Areas, Heights],
    queries: [Low],
    producers: [Measure, Appraise, OnlyHeight],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Shop> {
    Home::open(RamMedia::new(disk), config()).unwrap().0
}

fn edit<T>(s: &Session<Shop>, f: impl FnMut(&mut Draft<'_, Shop, Edit>) -> Result<T, Error>) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn solid(x: f64, height: i64) -> Solid {
    let point = [x, 0., height as f64 / 10.];
    Solid {
        area: SpatialBox::new(point, point).unwrap(),
        height,
    }
}

fn region() -> IndexProbe {
    IndexProbe::overlapping(SpatialBox::new([0.; 3], [1., 1., 0.4]).unwrap()).unwrap()
}

fn probe(r: &Confined<'_, Shop>, _: &Work) -> Result<u64, Demanded<NoRefusal>> {
    let rows = r.probe::<Areas>(&region())?;
    Ok(rows
        .iter()
        .map(|row| row.value(Solid::HEIGHT).unwrap().present().unwrap() as u64)
        .sum())
}

fn pages(r: &Confined<'_, Shop>, _: &Work) -> Result<u64, Demanded<NoRefusal>> {
    let query = || Low { ceiling: 4 };
    let mut page = r.query(query())?;
    let mut answer = 0;
    loop {
        assert_eq!(
            page.plan(),
            QueryPlan::Ordered {
                index: "shop.height"
            }
        );
        for row in page.rows() {
            answer = answer * 10 + row.value(Solid::HEIGHT)?.present().unwrap() as u64;
        }
        let Some(next) = page.next() else {
            return Ok(answer);
        };
        page = r.query_after(query(), next)?;
    }
}

fn observe(home: &Home<Shop>, session: &Session<Shop>) -> [(u64, u64); 2] {
    let pin = session.pin().unwrap();
    let run =
        |key: &[u8], read: fn(&Confined<'_, Shop>, &Work) -> Result<u64, Demanded<NoRefusal>>| {
            let mut executions = 0;
            let reading = Reading::for_rows(key, &[]).with_queries();
            let result = home
                .save::<Measure>(&pin, reading, |r, work| {
                    executions += 1;
                    read(r, work)
                })
                .unwrap();
            (executions, result)
        };
    [run(b"probe", probe), run(b"pages", pages)]
}

#[test]
fn disclosed_predicate_changes_match_the_proved_vector_across_reopen() {
    const MODEL: &str =
        include_str!("../../../../../proofs/lean/HostSoundness/CacheRefinement.lean");
    let disk = RamDisk::new();
    // The Lean trace compares only the preceding answer for each of the
    // two predicates. Keep exactly those two slots across this script.
    let budget = worth_query_host::MemoBudget::entries(2.try_into().unwrap());
    let open_pair = || {
        Home::<Shop>::open(RamMedia::new(&disk), config().memo_budget(budget))
            .unwrap()
            .0
    };
    let home = open_pair();
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    edit(&editor, |d| {
        d.insert(solid(2., 2))?;
        d.insert(solid(2., 1))
    });
    assert_eq!(observe(&home, &editor), [(1, 0), (1, 12)]);
    assert_eq!(observe(&home, &editor), [(0, 0), (0, 12)]);
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open_pair();
    let editor = home.session(actor).unwrap();
    assert_eq!(observe(&home, &editor), [(0, 0), (0, 12)]);
    edit(&editor, |d| d.insert(Note { number: 7 }));
    assert_eq!(observe(&home, &editor), [(0, 0), (0, 12)]);
    let script = numbers(definition(MODEL, "predicateScript"));
    let expected = items(vector(MODEL, "predicate_vector"));
    assert_eq!(script.len(), expected.len());
    let mut row: Option<EntityRef<Solid>> = None;
    for (height, outcome) in script.into_iter().zip(expected) {
        let next = || solid(0., height as i64);
        row = edit(&editor, |d| match row {
            None => d.insert(next()).map(Some),
            Some(id) if height == 0 => d.delete(id).map(|()| None),
            Some(id) => {
                d.set(id, Solid::HEIGHT, next().height)?;
                d.set(id, Solid::AREA, next().area)?;
                Ok(Some(id))
            }
        });
        let [runs, found]: [u64; 2] = numbers(outcome).try_into().unwrap();
        let all = if found == 0 { 12 } else { 120 + found };
        assert_eq!(
            observe(&home, &editor),
            [(runs, found), (runs, all)],
            "height {height}"
        );
        assert_eq!(observe(&home, &editor), [(0, found), (0, all)]);
    }
}

#[test]
fn invisible_writes_change_neither_answers_nor_reuse_and_revocation_refences_a_pin() {
    let world = |hidden: bool| {
        let home = open(&RamDisk::new());
        let writer = principal(&home, "writer", EDITOR);
        let elsewhere = ScopeKey::named("private");
        grant(
            &home,
            ("private", writer),
            EDITOR,
            GrantTarget::Scope(elsewhere),
        );
        let writer = home.session(writer).unwrap();
        let reader = home.session(principal(&home, "reader", EDITOR)).unwrap();
        let limited = home.session(principal(&home, "limited", VIEWER)).unwrap();
        edit(&writer, |d| {
            for z in [3, 1, 2] {
                d.insert(solid(0., z))?;
            }
            Ok(())
        });
        let mut history = vec![observe(&home, &reader)];
        assert_eq!(history[0], [(1, 6), (1, 123)]);
        assert_eq!(observe(&home, &limited), [(1, 0), (1, 123)], "withheld box");
        let id = edit(&writer, |d| {
            if hidden {
                d.in_scope(elsewhere).insert(solid(0., 1)).map(Some)
            } else {
                d.insert(Note { number: 1 })?;
                Ok(None)
            }
        });
        history.push(observe(&home, &reader));
        // Force fresh execution with the private row still present. A warm
        // hit alone would not expose a disclosure bug in the read itself.
        let fresh = reader.pin().unwrap().ask_once::<Measure>(
            Reading::for_rows(b"fresh", &[]).with_queries(),
            |r, work| {
                assert_eq!(probe(r, work)?, 6);
                pages(r, work)
            },
        );
        assert_eq!(fresh.unwrap(), 123);
        if let Some(id) = id {
            assert_eq!(observe(&home, &writer), [(1, 7), (1, 1123)]);
            edit(&writer, |d| d.delete(id));
        } else {
            edit(&writer, |d| d.insert(Note { number: 2 }));
        }
        history.push(observe(&home, &reader));
        assert_eq!(history[1..], [[(0, 6), (0, 123)]; 2]);
        let pin = reader.pin().unwrap();
        let result = home.save::<Measure>(
            &pin,
            Reading::for_rows(b"revoke", &[]).with_queries(),
            |r, work| {
                let first = r.query(Low { ceiling: 4 })?;
                assert_eq!(probe(r, work)?, 6);
                let g = home.governance();
                g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))?;
                assert!(r
                    .query_after(Low { ceiling: 4 }, first.next().unwrap())?
                    .rows()
                    .is_empty());
                Ok(6)
            },
        );
        assert!(
            matches!(result, Err(Error::ReleaseUnavailable)),
            "{result:?}"
        );
        assert_eq!(observe(&home, &reader), [(1, 0), (1, 0)]);
        history
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn persisted_matches_survive_reopen_and_only_changed_projections_move() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    let id = edit(&editor, |d| {
        for z in [4, 1, 3, 2] {
            d.insert(solid(2., z))?;
        }
        d.insert(solid(0., 4))
    });
    assert_eq!(observe(&home, &editor), [(1, 4), (1, 12344)]);
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let editor = home.session(actor).unwrap();
    assert_eq!(observe(&home, &editor), [(0, 4), (0, 12344)]);
    // Only the sensitive box moves, in the same integer grid cell.
    edit(&editor, |d| d.set(id, Solid::AREA, solid(0., 5).area));
    assert_eq!(observe(&home, &editor), [(1, 0), (0, 12344)]);
    edit(&editor, |d| d.set(id, Solid::AREA, solid(0., 4).area));
    // The first spatial variant is valid again.
    assert_eq!(observe(&home, &editor), [(0, 4), (0, 12344)]);
    // The posting stays put but the disclosed row returned by the probe changes.
    edit(&editor, |d| d.set(id, Solid::HEIGHT, 3));
    assert_eq!(observe(&home, &editor), [(1, 3), (1, 12334)]);
}

#[test]
fn a_continuation_alone_tracks_its_predicate_through_a_nested_resident_hit() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = edit(&editor, |d| {
        for z in [2, 1] {
            d.insert(solid(0., z))?;
        }
        d.insert(solid(0., 3))
    });
    let first = editor.pin().unwrap().query(Low { ceiling: 4 }).unwrap();
    let cursor = first.next().unwrap();
    let read = || {
        let mut calls = 0;
        let parent = Reading::for_rows(cursor.as_bytes(), &[]);
        let answer = editor
            .pin()
            .unwrap()
            .ask_once::<Measure>(parent, |r, _| {
                calls += 1;
                r.produce::<Measure>(parent.with_queries(), |child, _| {
                    let last = child.query_after(Low { ceiling: 4 }, cursor)?;
                    Ok(last.rows()[0].value(Solid::HEIGHT)?.present().unwrap() as u64)
                })
            })
            .unwrap();
        (calls, answer)
    };
    assert_eq!(read(), (1, 3));
    assert_eq!(read(), (0, 3));
    edit(&editor, |d| d.set(id, Solid::HEIGHT, 4));
    assert_eq!(read(), (1, 4));
    let pin = editor.pin().unwrap();
    let refused = pin.ask_once::<Measure>(Reading::whole_tables(b"foreign"), |r, _| {
        r.query_after(Low { ceiling: 5 }, cursor)?;
        Ok(0)
    });
    assert!(matches!(
        refused,
        Err(Error::Cursor(worth_query_host::CursorRefusal::Foreign))
    ));
}

#[test]
fn a_handled_invalid_box_cannot_poison_a_later_lookup() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let invalid = IndexProbe::overlapping(SpatialBox::new([0.; 2], [1.; 2]).unwrap()).unwrap();
    let run = || {
        editor
            .pin()
            .unwrap()
            .ask_once::<Measure>(
                Reading::for_rows(b"fallback", &[]).with_queries(),
                |r, work| {
                    assert!(matches!(
                        r.probe::<Areas>(&invalid),
                        Err(Error::Unsupported { .. })
                    ));
                    pages(r, work)
                },
            )
            .unwrap()
    };
    assert_eq!(run(), 0);
    edit(&editor, |d| d.insert(Note { number: 1 }));
    assert_eq!(run(), 0);
}

#[test]
fn predicate_permission_is_separate_from_direct_rows_and_field_only_memos() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = edit(&editor, |d| d.insert(solid(0., 3)));
    let pin = editor.pin().unwrap();
    let direct = Reading::for_rows(b"direct", &[]);
    let denied = |r: &Confined<'_, Shop>, work: &Work| {
        assert!(matches!(
            probe(r, work),
            Err(Demanded::Host(Error::OutsideFootprint { .. }))
        ));
        assert!(matches!(
            pages(r, work),
            Err(Demanded::Host(Error::OutsideFootprint { .. }))
        ));
        Ok(0)
    };
    pin.ask_once::<Measure>(direct, denied).unwrap();
    let selected = pin.ask_once::<OnlyHeight>(direct.with_queries(), |r, work| {
        assert!(matches!(
            probe(r, work),
            Err(Demanded::Host(Error::OutsideFootprint { .. }))
        ));
        pages(r, work)
    });
    assert_eq!(selected.unwrap(), 3);
    let allowed = pin.ask_once::<Measure>(direct.with_queries(), |r, work| {
        assert!(matches!(r.view(id), Err(Error::OutsideFootprint { .. })));
        probe(r, work)
    });
    assert_eq!(allowed.unwrap(), 3);
}

mod causes;
mod exhaustive;
mod hidden;
mod typed;
