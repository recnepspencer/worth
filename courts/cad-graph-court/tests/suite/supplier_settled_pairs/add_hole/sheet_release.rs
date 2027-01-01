//! The face belongs to a part, but the dimension's immediate owner is a sheet.
use super::*;

#[entity(name = "sheet_release.drawing")]
pub struct Drawing {
    pub revision: u64,
}

#[entity(name = "sheet_release.sheet", disclosed_with = Drawing)]
pub struct Sheet {
    pub drawing: EntityRef<Drawing>,
}

#[derive(WorthEntity)]
#[worth(name = "sheet_release.dimension", disclosed_with = Sheet, via = sheet)]
pub struct Dimension {
    pub sheet: EntityRef<Sheet>,
    #[worth(fk(name = "sheet_release.measures", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Part>,
    #[worth(follows, within = part)]
    pub face: FollowRef<Face>,
}

#[action(name = "sheet_release.measure", writes(Drawing, Sheet, Dimension))]
pub fn measure(
    d: &mut Draft<'_, Design, Measure>,
    part: EntityRef<Part>,
    face: FollowRef<Face>,
) -> Result<(EntityRef<Drawing>, EntityRef<Sheet>, EntityRef<Dimension>), Error> {
    let drawing = d.in_scope(SUPPLIER_A).insert(Drawing { revision: 0 })?;
    let sheet = d.insert(Sheet { drawing })?;
    let dimension = d.insert(Dimension { sheet, part, face })?;
    Ok((drawing, sheet, dimension))
}

#[action(name = "sheet_release.publish", writes(Drawing::REVISION))]
pub fn publish(
    d: &mut Draft<'_, Design, Publish>,
    drawing: EntityRef<Drawing>,
    sheet: Option<EntityRef<Sheet>>,
) -> Result<(), Error> {
    match sheet {
        Some(sheet) => d.require_all_unbroken(sheet)?,
        None => d.require_all_unbroken(drawing)?,
    }
    d.set(drawing, Drawing::REVISION, 1)
}

#[action(name = "sheet_release.repair", writes(Dimension::FACE))]
pub fn repair_dimension(
    d: &mut Draft<'_, Design, RepairDimension>,
    dimension: EntityRef<Dimension>,
    face: EntityRef<Face>,
) -> Result<(), Error> {
    d.repair(dimension, Dimension::FACE, face)
}

#[part(
    entities(Drawing, Sheet, Dimension),
    actions(Measure, Publish, RepairDimension)
)]
impl Drafting {}

#[test]
fn only_the_immediate_owner_can_release_a_nested_dimension() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (_, part, _, _) = user.act(Stock { distant: 2 }).unwrap();
    let step = user.act(Stack { part }).unwrap();
    let pin = user.pin().unwrap();
    let original = pin.query(Scene).unwrap().rows()[1].id().unwrap();
    let (drawing, sheet, dimension) = user
        .act(Measure {
            part,
            face: pin.follow(original).unwrap(),
        })
        .unwrap();
    user.act(Rebuild {
        step,
        mode: Mode::Split,
        depth: 2,
    })
    .unwrap();
    let pin = user.pin().unwrap();
    assert_eq!(pin.broken(Dimension::FACE, sheet).unwrap(), [dimension]);
    let before = user.branch_head().unwrap();
    let publish = |sheet| user.act(Publish { drawing, sheet });
    let on_sheet = publish(Some(sheet));
    let on_drawing = publish(None);
    assert_eq!(
        (
            on_sheet
                .as_ref()
                .map_err(|e| e.spec().gate_reason.unwrap_or(e.code())),
            on_drawing.as_ref().map_err(|e| e.code()),
        ),
        (Err("broken_reference"), Err("HOST_UNSUPPORTED")),
        "require_all_unbroken(sheet), require_all_unbroken(drawing)"
    );
    assert_eq!(
        on_sheet.unwrap_err().spec().gate_subject,
        Some(dimension.id())
    );
    assert_eq!(user.branch_head().unwrap(), before);
    user.act(RepairDimension {
        dimension,
        face: pin.query(Scene).unwrap().rows()[1].id().unwrap(),
    })
    .unwrap();
    publish(Some(sheet)).unwrap();
    assert_eq!(user.pin().unwrap().row(drawing).unwrap().revision, 1);
}
