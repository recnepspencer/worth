//! One body, two generating features and independently authored selections.
mod dependencies;
mod movements;
mod optional;
use dependencies::{ByAnchor, CreateScale, Gauge, Marker, Page, ReadStanding, Scale};
use optional::*;

use super::faces::FaceKey;
use super::*;
use worth::open::HomeBuilder;
use worth::ops::{OpsHome, OpsReadExt};

#[entity(name = "release.body")]
pub struct Body {
    pub revision: u64,
    pub requested: Option<u64>,
}

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(name = "release.shape")]
#[repr(u8)]
pub enum Geometry {
    Edge = 1,
    Limit = 2,
    Suppressed = 3,
    Trimmed = 4,
    Absorbed = 5,
    Restored = 6,
    Split = 7,
    Duplicate = 8,
    Repeated = 9,
    ManualPlan = 10,
    ThreeWaySplit = 11,
}

#[derive(WorthEntity)]
#[worth(name = "release.feature", disclosed_with = Body)]
pub struct Feature {
    pub body: EntityRef<Body>,
    pub geometry: Geometry,
}

#[derive(WorthEntity)]
#[worth(name = "release.face", disclosed_with = Body, via = body, emitted, key(FaceKey))]
pub struct Face {
    pub body: EntityRef<Body>,
    #[worth(public_projection)]
    pub number: u64,
}

#[listing(name = "release.faces", from = Face, public, order_by(number))]
pub struct Faces;

#[derive(WorthEntity)]
#[worth(name = "release.face_pick", disclosed_with = Body)]
pub struct FacePick {
    pub body: EntityRef<Body>,
    #[worth(follows)]
    pub anchor: FollowRef<Face>,
}

#[entity(name = "release.mate_pick", disclosed_with = Body)]
pub struct MatePick {
    pub body: EntityRef<Body>,
    #[worth(follows, sensitive)]
    pub anchor: FollowRef<Face>,
}

#[settle(name = "release.build", reads(Feature::GEOMETRY), emits(Face))]
pub fn build(
    r: &mut ProducerReads<'_, Build>,
    feature: EntityRef<Feature>,
    rows: &mut RowSet<Build>,
) -> Result<u64, Unproduced> {
    let mut emit = |number| rows.put(FaceKey(number), NewFace { number });
    let geometry = r.read_field(feature, Feature::GEOMETRY)?;
    match geometry {
        Geometry::Edge => emit(1)?.renewable_birth(&FaceKey(100))?,
        Geometry::Limit => {
            emit(2)?;
        }
        Geometry::Suppressed => {}
        Geometry::Trimmed => emit(3)?.kept_from(FaceKey(1))?,
        Geometry::Absorbed => emit(3)?.merge_keeping(FaceKey(1), &[FaceKey(2)])?,
        Geometry::Restored => emit(4)?.renewable_birth(&FaceKey(100))?,
        Geometry::ManualPlan => {
            use worth::open::advanced_naming::NamePlan;
            type Scheme = <FollowRef<Face> as worth::platform::NameField>::Scheme;
            let slot = emit(7)?;
            let plan = NamePlan::birth::<Scheme>(&FaceKey(7));
            assert!(rows.name(slot, plan).is_err());
        }
        Geometry::Split | Geometry::ThreeWaySplit => {
            emit(5)?.split_from(FaceKey(2))?;
            emit(6)?.split_from(FaceKey(2))?;
            if matches!(geometry, Geometry::ThreeWaySplit) {
                emit(7)?.split_from(FaceKey(2))?;
            }
        }
        Geometry::Duplicate => {
            emit(8)?;
            let _ = emit(7)?.merge_keeping(FaceKey(1), &[FaceKey(1)]);
        }
        Geometry::Repeated => {
            emit(8)?;
            let slot = emit(7)?;
            slot.kept_from(FaceKey(1))?;
            let _ = slot.clone().kept_from(FaceKey(1));
        }
    }
    Ok(0)
}

// An address request on an unchanged subject must not travel with the name.
#[derive(WorthEntity)]
#[worth(name = "release.callout", disclosed_with = Body, via = body, local_key = FaceKey)]
pub struct Callout {
    pub body: EntityRef<Body>,
    #[worth(link = PointsAt)]
    pub face: EntityRef<Face>,
}

#[derive(WorthRelation)]
#[worth(name = "release.points_at", from = Callout, to = Face, max_out = 1, on_delete = block)]
pub struct PointsAt;

#[settle(
    name = "release.label",
    reads(Body::REQUESTED),
    targets(Face),
    emits(Callout)
)]
pub fn label(
    r: &mut ProducerReads<'_, Label>,
    body: EntityRef<Body>,
    rows: &mut RowSet<Label>,
) -> Result<u64, Unproduced> {
    if let Some(number) = r.read_field(body, Body::REQUESTED)? {
        let face = rows.target::<Face>(FaceKey(number))?.into();
        rows.put(FaceKey(0), NewCallout { face })?;
    }
    Ok(0)
}

#[action(name = "release.request", writes(Body::REQUESTED))]
pub fn request(
    d: &mut Draft<'_, Model, Request>,
    body: EntityRef<Body>,
    number: Option<u64>,
) -> Result<(), Error> {
    d.set(body, Body::REQUESTED, number)
}

#[action(name = "release.start", writes(Body, Feature))]
pub fn start(
    d: &mut Draft<'_, Model, Start>,
) -> Result<(EntityRef<Body>, EntityRef<Feature>, EntityRef<Feature>), Error> {
    let body = d.in_scope(SUPPLIER_A).insert(Body {
        revision: 0,
        requested: None,
    })?;
    let mut add = |geometry| d.insert(Feature { body, geometry });
    Ok((body, add(Geometry::Edge)?, add(Geometry::Limit)?))
}

#[action(name = "release.pick", writes(FacePick, MatePick))]
pub fn pick(
    d: &mut Draft<'_, Model, Pick>,
    body: EntityRef<Body>,
    edge: FollowRef<Face>,
    limit: FollowRef<Face>,
) -> Result<(EntityRef<FacePick>, EntityRef<MatePick>), Error> {
    Ok((
        d.insert(FacePick { body, anchor: edge })?,
        d.insert(MatePick {
            body,
            anchor: limit,
        })?,
    ))
}

#[action(name = "release.reshape", writes(Feature::GEOMETRY))]
pub fn reshape(
    d: &mut Draft<'_, Model, Reshape>,
    edge: EntityRef<Feature>,
    first: Geometry,
    limit: EntityRef<Feature>,
    second: Geometry,
) -> Result<(), Error> {
    d.set(edge, Feature::GEOMETRY, first)?;
    d.set(limit, Feature::GEOMETRY, second)
}

#[action(name = "release.publish", writes(Body::REVISION))]
pub fn publish(
    d: &mut Draft<'_, Model, Publish>,
    body: EntityRef<Body>,
    revision: u64,
) -> Result<(), Error> {
    d.require_all_unbroken(body)?;
    d.set(body, Body::REVISION, revision)
}

#[action(name = "release.publish_from_pick", writes(Body::REVISION))]
pub fn publish_from_pick(
    d: &mut Draft<'_, Model, PublishFromPick>,
    body: EntityRef<Body>,
    pick: EntityRef<FacePick>,
) -> Result<(), Error> {
    d.require_all_unbroken(pick)?;
    d.set(body, Body::REVISION, 1)
}

#[action(name = "release.repair", writes(MatePick::ANCHOR))]
pub fn repair(
    d: &mut Draft<'_, Model, Repair>,
    mate: EntityRef<MatePick>,
    face: EntityRef<Face>,
) -> Result<(), Error> {
    d.repair(mate, MatePick::ANCHOR, face)
}

#[derive(WorthPolicy)]
#[worth(name = "release.clean", gates(AllFollows))]
pub struct Clean;

#[derive(WorthBranch)]
#[worth(name = "released", policy = Clean)]
pub struct Released;

program! {
    pub struct Model;
    name: "release.program",
    declare: [Body, Feature, Face, Faces, Callout, PointsAt, Label, Request,
              FacePick, MatePick, Build, Start, Pick, Reshape, Publish, PublishFromPick,
              Repair, Clean, Released, Marker, ByAnchor, CreateScale, Page, Scale, Gauge, ReadStanding,
              Locator, Sheet, Dimension, Annotate, SelectFace,
              FixSelection, ReleaseSheet, Locate, Measure, Report, Selected],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Model> {
    let config = HomeConfig::new(
        HomeId::from_bytes([47; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([48; 32]),
    );
    HomeBuilder::<Model>::new(RamMedia::new(disk), config)
        .open()
        .unwrap()
        .0
}

struct Drawing {
    body: EntityRef<Body>,
    edge: EntityRef<Feature>,
    limit: EntityRef<Feature>,
    fillet: EntityRef<FacePick>,
    mate: EntityRef<MatePick>,
}

fn faces(user: &Session<Model>) -> Vec<EntityRef<Face>> {
    user.pin()
        .unwrap()
        .query(Faces)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect()
}

impl Drawing {
    fn new(user: &Session<Model>) -> Self {
        let (body, edge, limit) = user.act(Start {}).unwrap();
        let ids = faces(user);
        let pin = user.pin().unwrap();
        let (fillet, mate) = user
            .act(Pick {
                body,
                edge: pin.follow(ids[0]).unwrap(),
                limit: pin.follow(ids[1]).unwrap(),
            })
            .unwrap();
        Self {
            body,
            edge,
            limit,
            fillet,
            mate,
        }
    }

    fn edit(&self, first: Geometry, second: Geometry) -> Reshape {
        Reshape {
            edge: self.edge,
            first,
            limit: self.limit,
            second,
        }
    }

    fn release(&self) -> Publish {
        Publish {
            body: self.body,
            revision: 1,
        }
    }
}

#[test]
fn only_explicit_absorption_redirects_a_destroyed_piece() {
    for (change, absorb) in [(Geometry::Trimmed, false), (Geometry::Absorbed, true)] {
        let home = open(&RamDisk::new());
        let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let drawing = Drawing::new(&user);
        let original = faces(&user)[0];
        let name = user.pin().unwrap().follow(original).unwrap();
        user.act(drawing.edit(change, Geometry::Suppressed))
            .unwrap();
        let pin = user.pin().unwrap();
        let ids = faces(&user);
        assert_eq!(ids.len(), 1);
        let kept = ids[0];
        assert_eq!(pin.row(kept).unwrap().number, 3);
        assert_eq!(
            pin.followed(drawing.fillet, FacePick::ANCHOR).unwrap(),
            Followed::Live(kept)
        );
        assert_eq!(
            pin.followed(drawing.mate, MatePick::ANCHOR).unwrap(),
            if absorb {
                Followed::Live(kept)
            } else {
                Followed::Retired
            }
        );
        assert_eq!(pin.follow(kept).unwrap(), name);
        if !absorb {
            assert_eq!(kept, original);
        }
    }
}

#[test]
fn suppressed_root_resumes_its_occurrence_at_a_different_key() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    let original = faces(&user)[0];
    let name = user.pin().unwrap().follow(original).unwrap();
    let state = || {
        user.pin()
            .unwrap()
            .followed(drawing.fillet, FacePick::ANCHOR)
            .unwrap()
    };
    user.act(drawing.edit(Geometry::Suppressed, Geometry::Limit))
        .unwrap();
    assert_eq!(state(), Followed::Retired);
    assert_eq!(
        user.act(drawing.release()).unwrap_err().spec().gate_subject,
        Some(drawing.fillet.id())
    );
    user.act(drawing.edit(Geometry::Restored, Geometry::Limit))
        .unwrap();
    assert_eq!(state(), Followed::Live(original));
    let pin = user.pin().unwrap();
    assert_eq!(pin.row(original).unwrap().number, 4);
    assert_eq!(pin.follow(original).unwrap(), name);
}

#[test]
fn a_pick_cannot_stand_in_for_its_disclosure_owner() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    user.act(drawing.edit(Geometry::Suppressed, Geometry::Limit))
        .unwrap();
    assert_eq!(
        user.act(drawing.release()).unwrap_err().spec().gate_subject,
        Some(drawing.fillet.id())
    );
    let before = user.branch_head().unwrap();
    let error = user
        .act(PublishFromPick {
            body: drawing.body,
            pick: drawing.fillet,
        })
        .unwrap_err();
    assert_eq!(error.code(), "HOST_UNSUPPORTED");
    assert_eq!(user.branch_head().unwrap(), before);
}

#[test]
fn a_caught_manual_name_on_a_followed_table_still_refuses_publication() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    let before = user.branch_head().unwrap();
    let error = user
        .act(drawing.edit(Geometry::ManualPlan, Geometry::Limit))
        .unwrap_err();
    assert_eq!(
        error.producer_defect(),
        Some((
            "release.build",
            drawing.edge.id(),
            worth::platform::host::ProducerDefect::InvalidEmission
        )),
        "{error:?}"
    );
    assert_eq!(user.branch_head().unwrap(), before);
}

#[test]
fn caught_keeper_errors_poison_the_complete_batch() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    let before = user.branch_head().unwrap();
    let rows = faces(&user);
    for change in [Geometry::Duplicate, Geometry::Repeated] {
        assert!(user
            .act(drawing.edit(change, Geometry::Suppressed))
            .is_err());
        assert_eq!(user.branch_head().unwrap(), before);
        assert_eq!(faces(&user), rows);
    }
}

#[test]
fn a_new_mate_blocks_release_until_repaired() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    user.act(drawing.edit(Geometry::Edge, Geometry::Split))
        .unwrap();
    let pin = user.pin().unwrap();
    assert!(pin
        .broken(FacePick::ANCHOR, drawing.body)
        .unwrap()
        .is_empty());
    assert_eq!(
        pin.broken(MatePick::ANCHOR, drawing.body).unwrap(),
        [drawing.mate]
    );
    let before = user.branch_head().unwrap();
    let refused = user.act(drawing.release()).unwrap_err();
    assert_eq!(user.branch_head().unwrap(), before);
    assert_eq!(refused.spec().gate_reason, Some("broken_reference"));
    assert_eq!(refused.spec().gate_subject, Some(drawing.mate.id()));
    user.act(Repair {
        mate: drawing.mate,
        face: faces(&user)[1],
    })
    .unwrap();
    user.act(drawing.release()).unwrap();
    assert_eq!(user.pin().unwrap().row(drawing.body).unwrap().revision, 1);
}

#[test]
fn a_repaired_mate_returns_to_the_same_split_child_after_suppression() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    let split = || drawing.edit(Geometry::Edge, Geometry::Split);
    user.act(split()).unwrap();
    let child = faces(&user)[1];
    let name = user.pin().unwrap().follow(child).unwrap();
    user.act(Repair {
        mate: drawing.mate,
        face: child,
    })
    .unwrap();
    let state = || {
        user.pin()
            .unwrap()
            .followed(drawing.mate, MatePick::ANCHOR)
            .unwrap()
    };
    user.act(drawing.edit(Geometry::Edge, Geometry::Suppressed))
        .unwrap();
    assert_eq!(state(), Followed::Retired);
    user.act(split()).unwrap();
    assert_eq!(state(), Followed::Live(child));
    assert_eq!(user.pin().unwrap().follow(child).unwrap(), name);
}

#[test]
fn a_sensitive_broken_mate_gives_no_witness_to_a_release_writer() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (_, vendor) = grant_user(
        &home,
        "vendor",
        &[Ability::Read, Ability::Write],
        &[SUPPLIER_A],
    );
    let (_, outsider) = grant_user(&home, "other", ADMIN_RIGHTS, &[SUPPLIER_B]);
    let drawing = Drawing::new(&user);
    user.act(drawing.edit(Geometry::Edge, Geometry::Split))
        .unwrap();
    let hidden = outsider.pin().unwrap();
    assert!(!hidden.exists(drawing.body).unwrap());
    assert!(hidden
        .broken_references::<AllFollows, _>(drawing.body)
        .is_err());
    let denied = outsider.act(drawing.release()).unwrap_err();
    assert_eq!(denied.spec().gate_subject, None);
    assert_eq!(denied.spec().gate_reason, None);
    let pin = vendor.pin().unwrap();
    assert!(pin.exists(drawing.body).unwrap());
    assert!(pin
        .broken_references::<AllFollows, _>(drawing.body)
        .unwrap()
        .is_empty());
    assert_eq!(
        user.pin()
            .unwrap()
            .broken_references::<AllFollows, _>(drawing.body)
            .unwrap()[0]
            .row,
        drawing.mate.id()
    );
    let refused = vendor.act(drawing.release()).unwrap_err();
    assert_eq!(refused.spec().gate_subject, None);
    assert_eq!(refused.spec().gate_reason, None);
    user.act(Repair {
        mate: drawing.mate,
        face: faces(&user)[1],
    })
    .unwrap();
    vendor.act(drawing.release()).unwrap();
}

#[test]
fn a_clean_key_request_cannot_move_with_a_keeper() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let drawing = Drawing::new(&user);
    let request = |number| Request {
        body: drawing.body,
        number,
    };
    user.act(request(Some(1))).unwrap();
    let before = user.branch_head().unwrap();
    let trim = || drawing.edit(Geometry::Trimmed, Geometry::Limit);
    let refused = user.act(trim()).unwrap_err();
    assert_eq!(refused.code(), "REL_BROKEN_REFERENCE");
    assert_eq!(user.branch_head().unwrap(), before);
    user.act(request(None)).unwrap();
    user.act(trim()).unwrap();
    user.act(request(Some(3))).unwrap();
}
