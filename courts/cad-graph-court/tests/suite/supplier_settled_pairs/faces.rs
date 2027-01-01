//! A dimension selects a face across regeneration. A supplier can only
//! inspect clearance pairs whose two witnesses it may read.
use super::*;
use sha2::{Digest, Sha256};
use worth_query_host::Followed;
use worth_query_host::PairQuery;
use worth_query_open::{HomeBuilder, ProducerReads, RowSet, Unproduced};
use worth_query_ops::{OpsReadExt, ReadHeadOpsExt};

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(name = "drawing.shape")]
#[repr(u8)]
pub enum Shape {
    Whole = 1,
    Split = 2,
    Joined = 3,
    Empty = 5,
    Invalid = 6,
    WrongDonors = 7,
    Reshaped = 8,
}

#[derive(WorthEntity)]
#[worth(name = "drawing.part")]
pub struct Part {
    pub shape: Shape,
    pub length: i64,
}

#[derive(WorthRelation)]
#[worth(name = "drawing.includes", from = Part, to = Part, acyclic, cross_context)]
pub struct IncludesPart;

#[derive(WorthFold)]
#[worth(name = "drawing.total", along = IncludesPart, node(Part::LENGTH), summary = ExactSum<i64>,
        withheld_targets = "overall length requires every supplier's geometry")]
pub struct TotalLength;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "drawing.face_key", version = 1, life = owner)]
pub struct FaceKey(pub u64);

#[derive(WorthEntity)]
#[worth(name = "drawing.face", disclosed_with = Part, via = part, emitted, key(FaceKey))]
pub struct Face {
    pub part: EntityRef<Part>,
    pub number: u64,
    pub bounds: SpatialBox<3>,
}

#[derive(WorthIndex)]
#[worth(name = "drawing.faces", on = Face, spatial(bounds))]
pub struct FaceBoxes;

#[worth_query_decl::listing(name = "drawing.scene", from = Face, public, order_by(number))]
pub struct Scene;

#[derive(WorthEntity)]
#[worth(name = "drawing.dimension", disclosed_with = Part)]
pub struct Dimension {
    pub part: EntityRef<Part>,
    #[worth(follows)]
    pub face: FollowRef<Face>,
}

#[worth_query_host::settle(name = "drawing.regenerate", reads(Part::{SHAPE, LENGTH}), emits(Face))]
pub fn regenerate(
    r: &mut ProducerReads<'_, Regenerate>,
    part: EntityRef<Part>,
    rows: &mut RowSet<Regenerate>,
) -> Result<i64, Unproduced> {
    let extent = r.read_field(part, Part::LENGTH)?;
    let length = extent as f64;
    let mut emit = |number, x, size| {
        rows.put(
            FaceKey(number),
            NewFace {
                number,
                bounds: cube(x, 0., 0., size),
            },
        )
    };
    match r.read_field(part, Part::SHAPE)? {
        Shape::Whole => {
            emit(0, 0., length)?;
        }
        Shape::Split => {
            // Reverse emission order to rule out ordinal sibling identities.
            emit(2, length / 2., length / 2.)?.split_from(FaceKey(0))?;
            emit(1, 0., length / 2.)?.split_from(FaceKey(0))?;
        }
        Shape::Joined => {
            emit(3, 0., length)?.merged_from([FaceKey(2), FaceKey(1)])?;
        }
        Shape::Reshaped => {
            emit(3, 0., length)?;
        }
        Shape::WrongDonors => {
            emit(3, 0., length)?.merged_from([FaceKey(4), FaceKey(5)])?;
        }
        Shape::Empty => {}
        Shape::Invalid => {
            let row = emit(3, 0., length)?;
            let _ = row.merged_from([FaceKey(1), FaceKey(1)]);
        }
    }
    Ok(extent)
}

#[derive(WorthSettledRow)]
#[worth(
    name = "drawing.clearance",
    key(face, obstacle),
    witnessed_by(face, obstacle)
)]
pub struct Clearance {
    pub face: EntityRef<Face>,
    pub obstacle: EntityRef<PartnerPart>,
    pub gap: i64,
    #[worth(sensitive)]
    pub cost: Detailed<i64, NoRefusal>,
}

#[derive(WorthPairProducer)]
#[worth(name = "drawing.fit", left = FaceBoxes, right = PartnerBoxes, row = Clearance,
        pad = 0.25, reads(Face::BOUNDS, PartnerPart::BOUNDS), sensitive_detail(PartnerPart::UNIT_COST))]
pub struct CheckClearance;

#[worth_query_host::action(name = "drawing.seed", writes(Part, IncludesPart, PartnerPart))]
pub fn seed(
    d: &mut Draft<'_, Drawing, Seed>,
    private_length: i64,
    private_cost: i64,
    visible_cost: i64,
) -> Result<(EntityRef<Part>, EntityRef<Part>), Error> {
    let part = d.in_scope(SUPPLIER_B).insert(Part {
        shape: Shape::Whole,
        length: 4,
    })?;
    let hidden = d.in_scope(SUPPLIER_A).insert(Part {
        shape: Shape::Whole,
        length: private_length,
    })?;
    d.relate::<IncludesPart>(part, hidden)?;
    for (scope, unit_cost) in [(SUPPLIER_A, private_cost), (SUPPLIER_B, visible_cost)] {
        d.in_scope(scope).insert(PartnerPart {
            bounds: cube(3., 0., 0., 1.),
            clearance_um: 5,
            unit_cost,
        })?;
    }
    Ok((part, hidden))
}

#[worth_query_host::action(name = "drawing.select", writes(Dimension))]
pub fn select(
    d: &mut Draft<'_, Drawing, Select>,
    part: EntityRef<Part>,
    face: FollowRef<Face>,
) -> Result<EntityRef<Dimension>, Error> {
    d.insert(Dimension { part, face })
}

#[worth_query_host::action(name = "drawing.edit", writes(Part::SHAPE))]
pub fn edit(
    d: &mut Draft<'_, Drawing, Edit>,
    part: EntityRef<Part>,
    shape: Shape,
    require_live: bool,
) -> Result<(), Error> {
    if require_live {
        d.unbroken(Dimension::FACE, part)?;
    }
    d.set(part, Part::SHAPE, shape)
}

#[worth_query_host::action(name = "drawing.resize", writes(Part::LENGTH))]
pub fn resize(
    d: &mut Draft<'_, Drawing, Resize>,
    part: EntityRef<Part>,
    length: i64,
) -> Result<(), Error> {
    d.set(part, Part::LENGTH, length)
}

worth_program! {
    pub struct Drawing;
    name: "drawing.program",
    declare: [Part, IncludesPart, TotalLength, Face, FaceBoxes, Scene, Dimension, Regenerate,
              PartnerPart, PartnerBoxes, Clearance, CheckClearance, Seed, Select, Edit, Resize],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn drawing() -> Home<Drawing> {
    let config = HomeConfig::new(
        HomeId::from_bytes([41; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([42; 32]),
    )
    .birth_key(super::super::paired_key());
    HomeBuilder::<Drawing>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_pair_producer::<CheckClearance>(
            |r, a, b| {
                let face = r.read_field(a, Face::BOUNDS)?;
                let obstacle = r.read_field(b, PartnerPart::BOUNDS)?;
                Ok(Some(ClearanceOpen {
                    gap: ((obstacle.min()[0] - face.max()[0]) * 1000.) as i64,
                }))
            },
            Box::new(|r, _, b, open| Ok(r.read_field(b, PartnerPart::UNIT_COST)? + open.gap.abs())),
        )
        .open()
        .unwrap()
        .0
}

fn faces(
    pin: &impl worth_query_host::ReadSource<Drawing>,
    part: EntityRef<Part>,
) -> Vec<EntityRef<Face>> {
    pin.as_view()
        .query(Scene)
        .unwrap()
        .rows()
        .iter()
        .filter(|row| row.decode().unwrap().part == part)
        .map(|row| row.id().unwrap())
        .collect()
}

/// Encode the actual released coordinates, identities and pair payloads.
fn viewport(pin: &impl worth_query_host::ReadSource<Drawing>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for row in pin.as_view().query(Scene).unwrap().rows() {
        let id = row.id().unwrap();
        let face = row.decode().unwrap();
        bytes.extend(id.id().to_le_bytes());
        bytes.extend(face.part.id().to_le_bytes());
        bytes.extend(face.number.to_le_bytes());
        for x in face.bounds.min().into_iter().chain(face.bounds.max()) {
            bytes.extend(x.to_le_bytes());
        }
        let pairs = pin
            .as_view()
            .pairs::<CheckClearance>(PairQuery::Left(id))
            .unwrap()
            .complete()
            .unwrap();
        bytes.extend(pairs.len().to_le_bytes());
        for (key, pair) in pairs {
            bytes.extend(key.id().to_le_bytes());
            bytes.extend(
                present(pair.value(Clearance::OBSTACLE).unwrap())
                    .id()
                    .to_le_bytes(),
            );
            bytes.extend(present(pair.value(Clearance::GAP).unwrap()).to_le_bytes());
            match pair.value(Clearance::COST).unwrap() {
                Disclosed::Present(Detailed::Computed(cost)) => {
                    bytes.push(1);
                    bytes.extend(cost.to_le_bytes());
                }
                Disclosed::Withheld => bytes.push(0),
                other => panic!("unexpected detail: {other:?}"),
            }
        }
    }
    bytes
}

#[test]
fn split_undo_and_merge_preserve_the_selected_face_and_preview_digest() {
    let home = drawing();
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (part, other) = user
        .act(Seed {
            private_length: 2,
            private_cost: 10,
            visible_cost: 8,
        })
        .unwrap();
    let pin = user.pin().unwrap();
    let original = faces(&pin, part)[0];
    let select = |id| {
        user.act(Select {
            part,
            face: user.pin().unwrap().follow(id).unwrap(),
        })
        .unwrap()
    };
    let dimension = select(original);
    let state = |d| user.pin().unwrap().followed(d, Dimension::FACE).unwrap();
    assert_eq!(state(dimension), Followed::Live(original));
    let change = |shape, require_live| Edit {
        part,
        shape,
        require_live,
    };
    let apply = |shape| user.act(change(shape, false)).unwrap();
    let head = user.branch_head().unwrap();
    let refused = user.act(change(Shape::Split, true)).err().unwrap();
    assert_eq!(refused.spec().gate_reason, Some("broken_reference"));
    assert_eq!(user.branch_head().unwrap(), head);
    let (preview, staged) = user
        .with((&user.plan(change(Shape::Split, false)).unwrap(), None))
        .and_then(|proposal| {
            proposal.inspect(|_, p| {
                assert!(matches!(
                    p.followed(dimension, Dimension::FACE)?,
                    Followed::Broken { .. }
                ));
                Ok(Sha256::digest(viewport(p)))
            })
        })
        .unwrap()
        .settled()
        .unwrap();
    assert_eq!(state(dimension), Followed::Live(original));
    staged.publish().unwrap();
    let split = user.pin().unwrap();
    assert_eq!(preview, Sha256::digest(viewport(&split)));
    assert_ne!(preview, Sha256::digest(viewport(&pin)));
    assert_eq!(
        split.broken(Dimension::FACE, part).unwrap(),
        vec![dimension]
    );
    // No explicit branch policy in this program. Assembly still installs
    // the whole set of obligations, partitioned by the exact owner.
    let breaks = |owner| split.broken_references::<AllFollows, _>(owner).unwrap();
    assert_eq!(breaks(part)[0].row, dimension.id());
    assert!(breaks(other).is_empty());
    let children = faces(&split, part);
    assert_eq!(children.len(), 2);
    let mut expected = children.clone();
    expected.sort();
    assert_eq!(
        state(dimension),
        Followed::Broken {
            candidates: expected
        }
    );
    user.history().undo(&user.branch_head().unwrap()).unwrap();
    assert_eq!(state(dimension), Followed::Live(original));
    assert!(user
        .pin()
        .unwrap()
        .broken(Dimension::FACE, part)
        .unwrap()
        .is_empty());
    user.history().redo(&user.branch_head().unwrap()).unwrap();
    let selected = children.iter().copied().map(select).collect::<Vec<_>>();
    let before = user.branch_head().unwrap();
    assert!(user.act(change(Shape::Invalid, false)).is_err());
    assert_eq!(user.branch_head().unwrap(), before);
    apply(Shape::Joined);
    let merged = faces(&user.pin().unwrap(), part);
    assert_eq!(merged.len(), 1);
    for d in selected.into_iter().chain([dimension]) {
        assert_eq!(state(d), Followed::Live(merged[0]));
    }
    let before = user.branch_head().unwrap();
    assert!(user.act(change(Shape::WrongDonors, false)).is_err());
    assert_eq!(user.branch_head().unwrap(), before);
    // Plain put takes the unranked, deferred naming path on this table.
    let selection = user.pin().unwrap().follow(merged[0]).unwrap();
    apply(Shape::Reshaped);
    let resize = || Resize { part, length: 2 };
    let what_if = user
        .with(resize())
        .and_then(|staged| staged.into_inspected(|(), p| Ok(Sha256::digest(viewport(p)))))
        .unwrap();
    assert_ne!(what_if, Sha256::digest(viewport(&user.pin().unwrap())));
    user.act(resize()).unwrap();
    assert_eq!(state(dimension), Followed::Live(merged[0]));
    assert_eq!(user.pin().unwrap().follow(merged[0]).unwrap(), selection);
    assert_eq!(what_if, Sha256::digest(viewport(&user.pin().unwrap())));
}

#[test]
fn supplier_viewport_hides_private_geometry_and_sensitive_pair_detail() {
    let world = |private_length, private_cost, visible_cost| {
        let home = drawing();
        let (_, admin) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let (_, vendor) = grant_user(&home, "vendor", &[Ability::Read], &[SUPPLIER_B]);
        let (part, hidden) = admin
            .act(Seed {
                private_length,
                private_cost,
                visible_cost,
            })
            .unwrap();
        let all = admin.pin().unwrap();
        let view = vendor.pin().unwrap();
        let window = cube(-1., -1., -1., 10.);
        let visible = view.probe::<FaceBoxes>(window).unwrap();
        assert_eq!(all.probe::<FaceBoxes>(window).unwrap().len(), 2);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].decode().unwrap().part, part);
        assert!(view.get_row(hidden).unwrap().is_none());
        assert!(faces(&view, hidden).is_empty());
        let hidden_face = faces(&all, hidden)[0];
        assert!(view.get_row(hidden_face).unwrap().is_none());
        assert!(view.follow(hidden_face).is_err());
        assert!(view
            .pairs::<CheckClearance>(PairQuery::Left(hidden_face))
            .unwrap()
            .complete()
            .unwrap()
            .is_empty());
        let face = visible[0].id().unwrap();
        let pairs = view
            .pairs::<CheckClearance>(PairQuery::Left(face))
            .unwrap()
            .complete()
            .unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(
            pairs[0].1.value(Clearance::COST).unwrap(),
            Disclosed::Withheld
        );
        assert_eq!(present(pairs[0].1.value(Clearance::GAP).unwrap()), -1000);
        assert_eq!(
            all.pairs::<CheckClearance>(PairQuery::Left(face))
                .unwrap()
                .complete()
                .unwrap()
                .len(),
            2
        );
        let Whole::Known(total) = all.fold::<TotalLength>(part).unwrap() else {
            panic!("integrator lost a part");
        };
        assert_eq!(total.total(), Some((2, 4 + i128::from(private_length))));
        assert!(matches!(
            view.fold::<TotalLength>(part).unwrap(),
            Whole::Undisclosed
        ));
        (viewport(&all), viewport(&view))
    };
    let (complete, released) = world(2, 19, 25);
    for (changed, supplier) in [world(5, 19, 25), world(2, 80, 25), world(2, 19, 75)] {
        assert_ne!(complete, changed);
        assert_eq!(released, supplier);
    }
}
