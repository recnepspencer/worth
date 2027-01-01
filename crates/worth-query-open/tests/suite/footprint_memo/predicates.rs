//! The same edits cross the spatial boundary and the second page of an
//! ordered query. Only the query sees the two fixed rows on page one.
use crate::suite::fixture::{
    config, grant, packed, principal, TextKey, TurnedDown, EDITOR, SCOPE, VIEWER,
};
use crate::suite::lean_vectors::{definition, items, numbers, vector};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::lowering::{NoRefusal, WorthProducer};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey, SpatialBox, WorthEntity,
    WorthIndex, WorthQuery,
};
use worth_query_host::{
    Confined, Demanded, Draft, Error, GrantTarget, Home, PinnedSnapshot, RawBytes, Session,
    SnapshotRead,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::QueryPlan;

mod causes;
mod exhaustive;
mod hidden;
mod shop;
mod typed;
use shop::{open, watched, Look, Measuring};

#[derive(WorthEntity)]
#[worth(name = "shop.solid", keyed = TextKey)]
pub struct Solid {
    #[worth(sensitive)]
    area: SpatialBox<3>,
    height: i64,
}

#[derive(WorthEntity)]
#[worth(name = "shop.note")]
pub struct Note {
    number: u64,
}

#[derive(WorthIndex)]
#[worth(name = "shop.area", on = Solid, spatial(area))]
pub struct Areas;

#[derive(WorthIndex)]
#[worth(name = "shop.height", on = Solid, ordered(height))]
pub struct Heights;

#[derive(WorthQuery)]
#[worth(name = "shop.low", from = Solid, public, order_by(height), select(height), limit = 2)]
pub struct Low {
    #[worth(on = height, cmp = "<=")]
    ceiling: i64,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.measure", question = shop::Measuring, output = u64, reads(Solid::AREA, Solid::HEIGHT), probes(Areas), uses(Measure), memo = none)]
pub struct Measure;

/// A measure that may be declined.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.appraise", question = shop::Appraising, output = u64, refusal = TurnedDown, reads(Solid::AREA), uses(Measure, Appraise), memo = none)]
pub struct Appraise;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.height_only", question = shop::Measuring, output = u64, memo(Solid::HEIGHT), reads(Solid::HEIGHT), probes(Areas))]
pub struct OnlyHeight;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "shop.op")]
#[repr(u8)]
pub enum ShopOp {
    InsertSolid {
        scope_raw: Option<u64>,
        x_tenths: i64,
        height: i64,
    } = 1,
    SetSolidHeight {
        scope_raw: Option<u64>,
        solid: EntityRef<Solid>,
        height: i64,
    } = 2,
    SetSolidArea {
        solid: EntityRef<Solid>,
        area: SpatialBox<3>,
    } = 3,
    DeleteSolid {
        solid: EntityRef<Solid>,
    } = 4,
    MoveSolidScope {
        solid: EntityRef<Solid>,
        scope_raw: u64,
    } = 5,
    InsertNote {
        number: u64,
    } = 6,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.shop_out",version=1,life=owner)]
pub struct ShopOut {
    pub solids: worth_query_decl::BoundedVec<EntityRef<Solid>, 4096>,
    pub notes: worth_query_decl::BoundedVec<EntityRef<Note>, 4096>,
}

pub type Edit = EditShop;
#[worth_query_host::action(name = "shop.edit", writes(Solid, Note))]
pub fn edit_shop(
    d: &mut Draft<'_, Shop, Edit>,
    ops: worth_query_decl::BoundedVec<ShopOp, 4096>,
) -> Result<ShopOut, Error> {
    let mut out = ShopOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            ShopOp::InsertSolid {
                scope_raw,
                x_tenths,
                height,
            } => {
                let row = solid(x_tenths as f64 / 10.0, height);
                let id = match scope_raw {
                    Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert(row)?,
                    None => d.insert(row)?,
                };
                out.solids.try_push(id)?;
            }
            ShopOp::SetSolidHeight {
                scope_raw,
                solid,
                height,
            } => match scope_raw {
                Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).set(
                    solid,
                    Solid::HEIGHT,
                    height,
                )?,
                None => d.set(solid, Solid::HEIGHT, height)?,
            },
            ShopOp::SetSolidArea { solid, area } => d.set(solid, Solid::AREA, area)?,
            ShopOp::DeleteSolid { solid } => d.delete(solid)?,
            ShopOp::MoveSolidScope { solid, scope_raw } => {
                d.move_scope(solid, ScopeKey::__from_raw_storage(scope_raw))?;
            }
            ShopOp::InsertNote { number } => out.notes.try_push(d.insert(Note { number })?)?,
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Shop;
    name: "shop",



    declare: [Areas, Heights, Solid, Note, Edit, Low, Measure, Appraise, OnlyHeight, causes::Noted],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn edit(s: &Session<Shop>, ops: Vec<ShopOp>) -> ShopOut {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}

fn solid(x: f64, height: i64) -> Solid {
    let point = [x, 0., height as f64 / 10.];
    Solid {
        area: SpatialBox::new(point, point).unwrap(),
        height,
    }
}

/// How often one measure ran for `pin`, and its answer.
fn saved(home: &Home<Shop>, pin: &PinnedSnapshot<Shop>, look: Look) -> (u64, u64) {
    let (answer, ran) = runs::<_, Measure, _>(home, pin, || home.save::<Measure>(pin, look));
    (ran, answer.unwrap())
}

fn observe(home: &Home<Shop>, session: &Session<Shop>) -> [(u64, u64); 2] {
    let pin = session.pin().unwrap();
    [Look::Probe, Look::Pages].map(|look| saved(home, &pin, look))
}

#[test]
fn disclosed_predicate_changes_match_the_proved_vector_across_reopen() {
    const MODEL: &str =
        include_str!("../../../../../proofs/lean/HostSoundness/CacheRefinement.lean");
    let disk = RamDisk::new();
    // The Lean trace compares only the preceding answer for each of the
    // two predicates. Keep exactly those two slots across this script.
    let budget = worth_query_open::MemoBudget::entries(2.try_into().unwrap());
    let open_pair = || watched(&disk, config().memo_budget(budget)).0;
    let home = open_pair();
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    edit(
        &editor,
        vec![
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 2,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 1,
            },
        ],
    );
    assert_eq!(observe(&home, &editor), [(1, 0), (1, 12)]);
    assert_eq!(observe(&home, &editor), [(0, 0), (0, 12)]);
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open_pair();
    let editor = home.session(actor).unwrap();
    assert_eq!(observe(&home, &editor), [(0, 0), (0, 12)]);
    edit(&editor, vec![ShopOp::InsertNote { number: 7 }]);
    assert_eq!(observe(&home, &editor), [(0, 0), (0, 12)]);
    let script = numbers(definition(MODEL, "predicateScript"));
    let expected = items(vector(MODEL, "predicate_vector"));
    assert_eq!(script.len(), expected.len());
    let mut row: Option<EntityRef<Solid>> = None;
    for (height, outcome) in script.into_iter().zip(expected) {
        let next = solid(0., height as i64);
        row = match row {
            None => Some(
                edit(
                    &editor,
                    vec![ShopOp::InsertSolid {
                        scope_raw: None,
                        x_tenths: 0,
                        height: height as i64,
                    }],
                )
                .solids[0],
            ),
            Some(id) if height == 0 => {
                edit(&editor, vec![ShopOp::DeleteSolid { solid: id }]);
                None
            }
            Some(id) => {
                edit(
                    &editor,
                    vec![
                        ShopOp::SetSolidHeight {
                            scope_raw: None,
                            solid: id,
                            height: next.height,
                        },
                        ShopOp::SetSolidArea {
                            solid: id,
                            area: next.area,
                        },
                    ],
                );
                Some(id)
            }
        };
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
        let (home, watch) = watched(&RamDisk::new(), config());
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
        edit(
            &writer,
            [3, 1, 2]
                .into_iter()
                .map(|height| ShopOp::InsertSolid {
                    scope_raw: None,
                    x_tenths: 0,
                    height,
                })
                .collect(),
        );
        let mut history = vec![observe(&home, &reader)];
        assert_eq!(history[0], [(1, 6), (1, 123)]);
        assert_eq!(observe(&home, &limited), [(1, 0), (1, 123)], "withheld box");
        let id = if hidden {
            Some(
                edit(
                    &writer,
                    vec![ShopOp::InsertSolid {
                        scope_raw: Some(elsewhere.get()),
                        x_tenths: 0,
                        height: 1,
                    }],
                )
                .solids[0],
            )
        } else {
            edit(&writer, vec![ShopOp::InsertNote { number: 1 }]);
            None
        };
        history.push(observe(&home, &reader));
        // Force fresh execution with the private row still present. A warm
        // hit alone would not expose a disclosure bug in the read itself.
        let pin = reader.pin().unwrap();
        let fresh = |look: Look| pin.once::<Measure>(look.tagged(1)).unwrap();
        assert_eq!([fresh(Look::Probe), fresh(Look::Pages)], [6, 123]);
        if let Some(id) = id {
            assert_eq!(observe(&home, &writer), [(1, 7), (1, 1123)]);
            edit(&writer, vec![ShopOp::DeleteSolid { solid: id }]);
        } else {
            edit(&writer, vec![ShopOp::InsertNote { number: 2 }]);
        }
        history.push(observe(&home, &reader));
        assert_eq!(history[1..], [[(0, 6), (0, 123)]; 2]);
        let pin = reader.pin().unwrap();
        let result = watch.hold.during(
            || home.save::<Measure>(&pin, Look::Turned),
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
            matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{result:?}"
        );
        assert_eq!(observe(&home, &reader), [(1, 0), (1, 0)]);
        history
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn an_unpartitioned_spatial_memo_reopens_from_the_single_value_wire_format() {
    use worth_query_decl::lowering::encode_column;

    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    let ask = |home: &Home<Shop>, editor: &Session<Shop>| {
        saved(home, &editor.pin().unwrap(), Look::Probe)
    };
    // Start empty, so no stored row can supply the operand bytes.
    assert_eq!(ask(&home, &editor), (1, 0));
    // Include the stored byte-string length. Searching for the area alone
    // would also match a new pair representation containing the same area.
    let worth_query_decl::lowering::RawIndexProbe::Overlaps(area) =
        worth_query_decl::lowering::RawIndexProbe::overlapping(shop::region()).unwrap()
    else {
        unreachable!()
    };
    let single = encode_column(&area).unwrap().into_vec();
    let mut frame = u32::try_from(single.len()).unwrap().to_le_bytes().to_vec();
    frame.extend(single);
    let wal = disk.contents("wal/0000000000000001.wal").unwrap();
    assert!(wal.windows(frame.len()).any(|bytes| bytes == frame));
    drop(editor);
    home.close().unwrap();
    drop(home);

    let home = open(&disk);
    let editor = home.session(actor).unwrap();
    edit(
        &editor,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 20,
            height: 2,
        }],
    );
    assert_eq!(ask(&home, &editor), (0, 0));
    edit(
        &editor,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 0,
            height: 3,
        }],
    );
    assert_eq!(ask(&home, &editor), (1, 3));
}

#[test]
fn persisted_matches_survive_reopen_and_only_changed_projections_move() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let editor = home.session(actor).unwrap();
    let id = edit(
        &editor,
        vec![
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 4,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 1,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 3,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 20,
                height: 2,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height: 4,
            },
        ],
    )
    .solids[4];
    assert_eq!(observe(&home, &editor), [(1, 4), (1, 12344)]);
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let editor = home.session(actor).unwrap();
    assert_eq!(observe(&home, &editor), [(0, 4), (0, 12344)]);
    // Only the sensitive box moves, in the same integer grid cell.
    edit(
        &editor,
        vec![ShopOp::SetSolidArea {
            solid: id,
            area: solid(0., 5).area,
        }],
    );
    assert_eq!(observe(&home, &editor), [(1, 0), (0, 12344)]);
    edit(
        &editor,
        vec![ShopOp::SetSolidArea {
            solid: id,
            area: solid(0., 4).area,
        }],
    );
    // The first spatial variant is valid again.
    assert_eq!(observe(&home, &editor), [(0, 4), (0, 12344)]);
    // The posting stays put but the disclosed row returned by the probe changes.
    edit(
        &editor,
        vec![ShopOp::SetSolidHeight {
            scope_raw: None,
            solid: id,
            height: 3,
        }],
    );
    assert_eq!(observe(&home, &editor), [(1, 3), (1, 12334)]);
}

#[test]
fn a_continuation_alone_tracks_its_predicate_through_a_nested_resident_hit() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let id = edit(
        &editor,
        vec![
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height: 2,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height: 1,
            },
            ShopOp::InsertSolid {
                scope_raw: None,
                x_tenths: 0,
                height: 3,
            },
        ],
    )
    .solids[2];
    let first = editor.pin().unwrap().query(Low { ceiling: 4 }).unwrap();
    let cursor = first.next().unwrap();
    let after = |ceiling| {
        let cursor = RawBytes::try_new(cursor.as_bytes().to_vec()).unwrap();
        Measuring::from(Look::After(cursor, ceiling))
    };
    let read = || {
        let pin = editor.pin().unwrap();
        let through = Look::Through(packed(&after(4)));
        let ask = || pin.once::<Measure>(through).unwrap();
        let (answer, ran) = runs::<_, Measure, _>(&home, &pin, ask);
        (ran, answer)
    };
    assert_eq!(read(), (2, 3));
    assert_eq!(read(), (0, 3));
    edit(
        &editor,
        vec![ShopOp::SetSolidHeight {
            scope_raw: None,
            solid: id,
            height: 4,
        }],
    );
    assert_eq!(read(), (2, 4));
    let pin = editor.pin().unwrap();
    let refused = pin.once::<Measure>(after(5));
    assert!(
        matches!(refused, Err(ref __e) if __e.cursor_refusal() == Some(worth_query_host::CursorRefusal::Foreign))
    );
}

#[test]
fn a_handled_invalid_box_cannot_poison_a_later_lookup() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let run = || {
        let pin = editor.pin().unwrap();
        pin.once::<Measure>(Look::PagesAfterInvalid).unwrap()
    };
    assert_eq!(run(), 0);
    edit(&editor, vec![ShopOp::InsertNote { number: 1 }]);
    assert_eq!(run(), 0);
}

#[test]
fn a_field_only_footprint_admits_queries_of_its_own_fields_alone() {
    let home = open(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    edit(
        &editor,
        vec![ShopOp::InsertSolid {
            scope_raw: None,
            x_tenths: 0,
            height: 3,
        }],
    );
    let pin = editor.pin().unwrap();
    // The recipe itself is refused the probe by area.
    assert_eq!(pin.once::<OnlyHeight>(Look::Pages).unwrap(), 3);
    assert_eq!(pin.once::<Measure>(Look::Probe).unwrap(), 3);
}
