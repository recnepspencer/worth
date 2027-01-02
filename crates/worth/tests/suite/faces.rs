use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth::ops::{CommitWork, OpsHome};
use worth::prelude::*;

#[entity(name = "cad.part", edits(insert, set(stage)))]
pub struct Part {
    pub stage: u64,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name = "cad.face_key", version = 1, life = owner)]
pub struct FaceKey(pub u64);

#[derive(WorthEntity)]
#[worth(name = "cad.face", disclosed_with = Part, via = part, emitted, key(FaceKey))]
pub struct Face {
    pub part: EntityRef<Part>,
    #[worth(public_projection)]
    pub number: u64,
}

#[listing(name = "cad.faces", from = Face, ability = Read, order_by(number))]
pub struct Faces {}

#[settle(name = "cad.build", reads(Part::STAGE), emits(Face))]
pub fn build(
    r: &mut ProducerReads<'_, Build>,
    part: EntityRef<Part>,
    rows: &mut RowSet<Build>,
) -> Result<u64, Unproduced> {
    let stage = r.read_field(part, Part::STAGE)?;
    let mut put = |number| rows.put(FaceKey(number), NewFace { number });
    match stage {
        0 => {
            let root: Slot<Face> = put(0)?;
            root.renewable_birth(&FaceKey(99))?;
        }
        1 => put(1)?.kept_from(FaceKey(0))?,
        2 => {
            put(2)?.split_from(FaceKey(1))?;
            put(3)?.split_from(FaceKey(1))?;
        }
        3 => put(4)?.merge_keeping(FaceKey(2), &[FaceKey(3)])?,
        _ => {}
    }
    Ok(stage)
}

#[entity(name = "cad.pick", disclosed_with = Part)]
pub struct FacePick {
    pub part: EntityRef<Part>,
    #[worth(follows)]
    pub face: FollowRef<Face>,
    #[worth(follows)]
    pub optional: Option<FollowRef<Face>>,
}

#[entity(name = "cad.drawing")]
pub struct Drawing {
    pub revision: u64,
}

#[entity(name = "cad.sheet", disclosed_with = Drawing)]
pub struct Sheet {
    pub drawing: EntityRef<Drawing>,
}

#[derive(WorthEntity)]
#[worth(name = "cad.dimension", disclosed_with = Sheet, via = sheet)]
pub struct Dimension {
    pub sheet: EntityRef<Sheet>,
    #[worth(fk(name = "cad.measures", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Part>,
    #[worth(follows, within = part)]
    pub face: FollowRef<Face>,
    #[worth(follows, within = part)]
    pub optional: Option<FollowRef<Face>>,
}

#[action(name = "cad.measure", writes(FacePick, Drawing, Sheet, Dimension))]
pub fn measure(
    d: &mut Draft<'_, Design, Measure>,
    part: EntityRef<Part>,
    face: FollowRef<Face>,
) -> Result<(EntityRef<FacePick>, EntityRef<Sheet>, EntityRef<Dimension>), Error> {
    let pick = d.insert(FacePick {
        part,
        face,
        optional: None,
    })?;
    let drawing = d.insert(Drawing { revision: 0 })?;
    let sheet = d.insert(Sheet { drawing })?;
    let dim = d.insert(Dimension {
        sheet,
        part,
        face,
        optional: Some(face),
    })?;
    Ok((pick, sheet, dim))
}

mod policy;
use policy::{Clean, ReleaseBranch, Waiver};

#[action(name = "cad.release", writes(Drawing::REVISION))]
pub fn release(
    draft: &mut Draft<'_, Design, Release>,
    sheet: EntityRef<Sheet>,
) -> Result<(), Error> {
    draft.require_all_unbroken(sheet)?;
    let drawing = draft
        .read_field(sheet, Sheet::DRAWING)?
        .ok_or_else(|| Error::not_found_entity(sheet.id()))?;
    draft.set(drawing, Drawing::REVISION, 1)
}

program! {
    pub struct Design;
    name: "cad",
    declare: [Part, Face, Faces, Build, FacePick, Drawing, Sheet, Dimension, Measure, Waiver, Clean, ReleaseBranch, Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(
    name = "cad.designer",
    main(Enter, Commit, Read, Write),
    Part(Read, Write),
    Drawing(Read, Write)
)]
pub struct Designer;

fn only_face(pin: &ReadHead<Design>) -> Result<EntityRef<Face>, Box<dyn std::error::Error>> {
    let page = pin.query(Faces {})?;
    let [face] = page.rows() else {
        return Err("expected one face".into());
    };
    Ok(face.id()?)
}

fn home() -> Result<Home<Design>, Error> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]));
    let (home, _) = HomeBuilder::<Design>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    Ok(home)
}

#[test]
fn a_split_blocks_sheet_release_until_the_faces_rejoin() -> Result<(), Box<dyn std::error::Error>> {
    let home = home()?;
    let s = home.session(home.enroll("designer", Designer)?)?;
    let part = s.act(Part::insert(NewPart { stage: 0 }))?;
    let pin = s.pin()?;
    let original = only_face(&pin)?;
    let (pick, sheet, dim) = s.act(Measure {
        part,
        face: pin.follow(original)?,
    })?;
    s.act(Part::edit(part).stage(1))?;
    let kept = only_face(&s.pin()?)?;
    assert_eq!(
        s.pin()?.followed(pick, FacePick::FACE)?,
        Followed::Live(kept)
    );
    let feed = OpsHome::new(&home).diagnostics().subscribe_transactions()?;
    let (_, receipt) = s.observe_publication(|s| s.act(Part::edit(part).stage(2)))?;
    let event = feed
        .poll()?
        .map_err(|_| "feed lagged")?
        .pop()
        .ok_or("missing event")?;
    assert_eq!(event.commit, receipt.ok_or("missing receipt")?.commit());
    let work: &CommitWork = event.work.as_deref().ok_or("missing report")?;
    assert!(work.producers_run.get("cad.build").is_some_and(|n| *n > 0));
    assert_eq!(work.global_scans, 0);
    let split = s.pin()?;
    assert_eq!(split.followed(pick, FacePick::OPTIONAL)?, None);
    assert!(split.broken(FacePick::OPTIONAL, part)?.is_empty());
    assert_eq!(split.broken(Dimension::FACE, sheet)?, [dim]);
    assert_eq!(split.broken(Dimension::OPTIONAL, sheet)?, [dim]);
    assert_eq!(
        split.followed(dim, Dimension::OPTIONAL)?,
        Some(split.followed(dim, Dimension::FACE)?)
    );
    let err = s
        .act(Release { sheet })
        .err()
        .ok_or("released broken sheet")?;
    assert_eq!(err.spec().gate_reason, Some("broken_reference"));
    s.act(Part::edit(part).stage(3))?;
    let pin = s.pin()?;
    let joined = only_face(&pin)?;
    assert_eq!(pin.followed(pick, FacePick::FACE)?, Followed::Live(joined));
    assert_eq!(pin.followed(dim, Dimension::FACE)?, Followed::Live(joined));
    s.act(Release { sheet })?;
    Ok(())
}
