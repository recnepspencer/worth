//! A linked pick participates in keys but need not feed an editable formula.
use super::*;

#[entity(name = "release.marker", disclosed_with = Sheet, via = sheet, unique(sheet, anchor), edits(insert))]
pub struct Marker {
    pub sheet: EntityRef<Sheet>,
    #[worth(fk(name = "release.marks", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Body>,
    #[worth(follows, within = part)]
    pub anchor: Option<FollowRef<Face>>,
}

#[listing(name = "release.by_anchor", from = Marker, public, require_index)]
pub struct ByAnchor {
    pub sheet: EntityRef<Sheet>,
    pub anchor: Option<FollowRef<Face>>,
}

#[test]
fn a_linked_unique_key_omits_empty_picks_and_hides_the_supplier() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (_, vendor) = grant_user(&home, "vendor", &[Ability::Read], &[SUPPLIER_B]);
    let (body, _, _) = user.act(Start {}).unwrap();
    let pick = user.pin().unwrap().follow(faces(&user)[0]).unwrap();
    let (_, sheet, _) = user.act(Annotate { body, anchor: None }).unwrap();
    let insert = |anchor| {
        user.act(Marker::insert(NewMarker {
            sheet,
            part: body,
            anchor,
        }))
    };
    insert(None).unwrap();
    insert(None).unwrap();
    let marker = insert(Some(pick)).unwrap();
    let before = user.branch_head().unwrap();
    let duplicate = insert(Some(pick)).unwrap_err();
    assert!(duplicate.to_string().contains("uniqueness"), "{duplicate}");
    assert_eq!(user.branch_head().unwrap(), before);
    let key = || ByAnchor {
        sheet,
        anchor: Some(pick),
    };
    let found = user.pin().unwrap().query(key()).unwrap();
    assert_eq!(found.rows().len(), 1);
    assert_eq!(found.rows()[0].id().unwrap(), marker);
    let hidden = vendor.pin().unwrap();
    assert!(hidden.exists(marker).unwrap());
    assert_eq!(
        hidden.followed(marker, Marker::ANCHOR).unwrap(),
        Some(Followed::Withheld)
    );
    assert!(hidden.query(key()).unwrap().rows().is_empty());
}

#[entity(name = "release.page")]
pub struct Page {
    pub revision: u64,
}

#[entity(name = "release.scale", disclosed_with = Page, via = page)]
pub struct Scale {
    pub page: EntityRef<Page>,
    #[worth(fk(name = "release.scales", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Body>,
    #[worth(follows, within = part)]
    pub anchor: Option<FollowRef<Face>>,
    pub length: i64,
    pub offset: FormulaField<i64>,
}

#[action(name = "release.create_scale", writes(Page, Scale))]
pub fn create_scale(
    d: &mut Draft<'_, Model, CreateScale>,
    part: EntityRef<Body>,
    anchor: FollowRef<Face>,
) -> Result<EntityRef<Scale>, Error> {
    let page = d.in_scope(SUPPLIER_B).insert(Page { revision: 0 })?;
    d.insert(Scale {
        page,
        part,
        anchor: Some(anchor),
        length: 41,
        offset: FormulaField::new("=length + 1"),
    })
}

#[test]
fn a_local_formula_ignores_an_unread_linked_pick() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (_, vendor) = grant_user(&home, "vendor", &[Ability::Read], &[SUPPLIER_B]);
    let (body, _, _) = user.act(Start {}).unwrap();
    let pick = user.pin().unwrap().follow(faces(&user)[0]).unwrap();
    let dim = user
        .act(CreateScale {
            part: body,
            anchor: pick,
        })
        .unwrap();
    let pin = vendor.pin().unwrap();
    assert_eq!(
        pin.followed(dim, Scale::ANCHOR).unwrap(),
        Some(Followed::Withheld)
    );
    assert_eq!(
        pin.formula_value(dim, Scale::OFFSET).unwrap(),
        Disclosed::Present(42)
    );
}

#[entity(name = "release.note", disclosed_with = Scale)]
pub struct Note {
    pub dimension: EntityRef<Scale>,
    pub value: FormulaField<i64>,
}

#[action(name = "release.note_dimension", writes(Body, Page, Scale, Note))]
pub fn note_dimension(d: &mut Draft<'_, Notes, NoteDimension>) -> Result<EntityRef<Note>, Error> {
    let part = d.in_scope(SUPPLIER_A).insert(Body {
        revision: 0,
        requested: None,
    })?;
    let page = d.in_scope(SUPPLIER_B).insert(Page { revision: 0 })?;
    let dimension = d.insert(Scale {
        page,
        part,
        length: 41,
        offset: FormulaField::new("=length + 1"),
        anchor: None,
    })?;
    d.insert(Note {
        dimension,
        value: FormulaField::new("=dimension.length + 2"),
    })
}

program! {
    pub struct Notes;
    name: "release.notes",
    declare: [Body, Feature, Face, Build, Page, Scale, Note, NoteDimension],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_child_formula_reads_an_owner_scalar_beside_a_linked_pick() {
    let config = HomeConfig::new(
        HomeId::from_bytes([49; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([50; 32]),
    );
    let (home, _) = HomeBuilder::<Notes>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap();
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (_, vendor) = grant_user(&home, "vendor", &[Ability::Read], &[SUPPLIER_B]);
    let note = user.act(NoteDimension {}).unwrap();
    assert_eq!(
        vendor
            .pin()
            .unwrap()
            .formula_value(note, Note::VALUE)
            .unwrap(),
        Disclosed::Present(43)
    );
}

#[derive(WorthEntity)]
#[worth(name = "release.tick", disclosed_with = Page, via = page, emitted, key(FaceKey))]
pub struct Tick {
    pub page: EntityRef<Page>,
    pub length: i64,
}

#[settle(name = "release.copy_anchor", reads(Scale::ANCHOR), emits(Tick))]
pub fn copy_anchor(
    r: &mut ProducerReads<'_, CopyAnchor>,
    scale: EntityRef<Scale>,
    rows: &mut RowSet<CopyAnchor>,
) -> Result<u64, Unproduced> {
    if r.followed(scale, Scale::ANCHOR)?.is_some() {
        rows.put(FaceKey(1), NewTick { length: 1 })?;
    }
    Ok(0)
}

program! {
    pub struct Ticks;
    name: "release.ticks",
    declare: [Body, Feature, Face, Build, Page, Scale, Tick, CopyAnchor],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_refused_emission_names_the_producer_and_the_linked_pick() {
    let config = HomeConfig::new(
        HomeId::from_bytes([51; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([52; 32]),
    );
    let Err(error) = HomeBuilder::<Ticks>::new(RamMedia::new(&RamDisk::new()), config).open()
    else {
        panic!("an emitted row cannot release its producer's linked pick");
    };
    let message = error.to_string();
    assert!(message.contains("release.copy_anchor"), "{message}");
    assert!(message.contains("release.scale.anchor"), "{message}");
}

#[derive(WorthEntity)]
#[worth(name = "release.gauge", disclosed_with = Page, via = page, unique(page, anchor))]
pub struct Gauge {
    pub page: EntityRef<Page>,
    #[worth(fk(name = "release.gauges", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Body>,
    #[worth(follows, within = part)]
    pub anchor: FollowRef<Face>,
    pub reading: FormulaField<u64>,
}

#[action(name = "release.read_standing", writes(Page, Gauge))]
pub fn read_standing(
    d: &mut Draft<'_, Model, ReadStanding>,
    part: EntityRef<Body>,
    anchor: FollowRef<Face>,
    use_standing: bool,
) -> Result<EntityRef<Gauge>, Error> {
    let page = d.in_scope(SUPPLIER_B).insert(Page { revision: 0 })?;
    let source = if use_standing {
        "=anchor_standing"
    } else {
        "=page.revision"
    };
    d.insert(Gauge {
        page,
        part,
        anchor,
        reading: FormulaField::new(source),
    })
}

#[test]
fn an_editable_formula_cannot_copy_a_linked_standing_into_an_open_field() {
    let home = open(&RamDisk::new());
    let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (part, _, _) = user.act(Start {}).unwrap();
    let anchor = user.pin().unwrap().follow(faces(&user)[0]).unwrap();
    let read = |use_standing| ReadStanding {
        part,
        anchor,
        use_standing,
    };
    let gauge = user.act(read(false)).unwrap();
    assert_eq!(
        user.pin()
            .unwrap()
            .formula_value(gauge, Gauge::READING)
            .unwrap(),
        Disclosed::Present(0)
    );
    let before = user.branch_head().unwrap();
    let error = user.act(read(true)).unwrap_err();
    assert!(
        matches!(
            error.producer_defect(),
            Some((
                "release.gauge",
                _,
                worth::platform::host::ProducerDefect::OutsideClass
            ))
        ),
        "{error:?}"
    );
    assert_eq!(user.branch_head().unwrap(), before);
}
