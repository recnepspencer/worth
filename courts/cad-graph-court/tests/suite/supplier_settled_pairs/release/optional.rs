//! Optional picks on a local feature and on an independently disclosed sheet.
use super::*;

#[entity(name = "release.locator", disclosed_with = Body, edits(insert, set(anchor)))]
pub struct Locator {
    pub body: EntityRef<Body>,
    #[worth(follows)]
    pub anchor: Option<FollowRef<Face>>,
}

#[entity(name = "release.sheet", structural)]
pub struct Sheet {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "release.dimension", disclosed_with = Sheet, via = sheet)]
pub struct Dimension {
    pub sheet: EntityRef<Sheet>,
    #[worth(fk(name = "release.measures", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Body>,
    #[worth(follows, within = part)]
    pub anchor: Option<FollowRef<Face>>,
}

#[read(program = Model, name = "release.selected")]
pub fn selected(
    r: &Reads,
    locator: EntityRef<Locator>,
) -> Answer<Option<Followed<EntityRef<Face>>>> {
    r.at(locator).anchor_followed()
}

fn status(observation: Option<Followed<EntityRef<Face>>>) -> u64 {
    match observation {
        None => 0,
        Some(Followed::Live(_)) => 1,
        Some(Followed::Broken { candidates }) => 10 + candidates.len() as u64,
        Some(Followed::Retired) => 2,
        Some(Followed::Withheld) => 3,
    }
}

#[settle(name = "release.locate", reads(Locator::ANCHOR))]
pub fn locate(
    r: &mut ProducerReads<'_, Locate>,
    locator: EntityRef<Locator>,
) -> Result<u64, Unproduced> {
    Ok(status(r.followed(locator, Locator::ANCHOR)?))
}

#[settle(name = "release.measure", reads(Dimension::ANCHOR))]
pub fn measure(
    r: &mut ProducerReads<'_, Measure>,
    dim: EntityRef<Dimension>,
) -> Result<u64, Unproduced> {
    Ok(status(r.followed(dim, Dimension::ANCHOR)?))
}

#[settle(name = "release.report", uses(Measure))]
pub fn report(
    r: &mut ProducerReads<'_, Report>,
    dim: EntityRef<Dimension>,
) -> Result<u64, Unproduced> {
    Ok(r.output::<Measure>(dim)?.unwrap_or_default())
}

#[action(name = "release.annotate", writes(Locator, Sheet, Dimension))]
pub fn annotate(
    d: &mut Draft<'_, Model, Annotate>,
    body: EntityRef<Body>,
    anchor: Option<FollowRef<Face>>,
) -> Result<(EntityRef<Locator>, EntityRef<Sheet>, EntityRef<Dimension>), Error> {
    let locator = d.insert(Locator { body, anchor })?;
    let sheet = d.in_scope(SUPPLIER_B).insert(Sheet { revision: 0 })?;
    let dim = d.insert(Dimension {
        sheet,
        part: body,
        anchor,
    })?;
    Ok((locator, sheet, dim))
}

#[action(name = "release.select", writes(Locator::ANCHOR, Dimension::ANCHOR))]
pub fn select_face(
    d: &mut Draft<'_, Model, SelectFace>,
    locator: EntityRef<Locator>,
    dim: EntityRef<Dimension>,
    anchor: Option<FollowRef<Face>>,
) -> Result<(), Error> {
    d.set(locator, Locator::ANCHOR, anchor)?;
    d.set(dim, Dimension::ANCHOR, anchor)
}

#[action(name = "release.fix", writes(Locator::ANCHOR, Dimension::ANCHOR))]
pub fn fix_selection(
    d: &mut Draft<'_, Model, FixSelection>,
    locator: EntityRef<Locator>,
    dim: EntityRef<Dimension>,
    face: EntityRef<Face>,
) -> Result<(), Error> {
    d.repair(locator, Locator::ANCHOR, face)?;
    d.repair(dim, Dimension::ANCHOR, face)
}

#[action(name = "release.sheet_release", writes(Sheet::REVISION))]
pub fn release_sheet(
    d: &mut Draft<'_, Model, ReleaseSheet>,
    sheet: EntityRef<Sheet>,
    field_only: bool,
) -> Result<(), Error> {
    if field_only {
        d.unbroken(Dimension::ANCHOR, sheet)?;
    } else {
        d.require_all_unbroken(sheet)?;
    }
    d.set(sheet, Sheet::REVISION, 1)
}

#[test]
fn optional_picks_distinguish_absence_split_repair_and_retirement() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (id, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (body, edge, limit) = user.act(Start {}).unwrap();
    let [other, original] = faces(&user)[..] else {
        panic!("expected two faces")
    };
    let (locator, sheet, dim) = user.act(Annotate { body, anchor: None }).unwrap();
    let (empty, _, empty_dim) = user.act(Annotate { body, anchor: None }).unwrap();
    let check = |pin: &ReadHead<Model>, expected: Option<Followed<EntityRef<Face>>>| {
        assert_eq!(pin.followed(locator, Locator::ANCHOR).unwrap(), expected);
        assert_eq!(pin.followed(dim, Dimension::ANCHOR).unwrap(), expected);
        assert_eq!(pin.read(Selected { locator }).unwrap(), expected);
        assert_eq!(
            pin.output::<Locate>(locator).unwrap(),
            Some(status(expected.clone()))
        );
        assert_eq!(pin.output::<Measure>(dim).unwrap(), Some(status(expected)));
        assert_eq!(pin.followed(empty, Locator::ANCHOR).unwrap(), None);
        assert_eq!(pin.followed(empty_dim, Dimension::ANCHOR).unwrap(), None);
    };
    let release = |user: &Session<Model>, broken: bool| {
        let pin = user.pin().unwrap();
        assert_eq!(
            pin.broken(Locator::ANCHOR, body).unwrap(),
            broken.then_some(locator).into_iter().collect::<Vec<_>>()
        );
        assert_eq!(
            pin.broken(Dimension::ANCHOR, sheet).unwrap(),
            broken.then_some(dim).into_iter().collect::<Vec<_>>()
        );
        for (result, subject) in [
            (user.act(Publish { body, revision: 1 }), locator.id()),
            (
                user.act(ReleaseSheet {
                    sheet,
                    field_only: false,
                }),
                dim.id(),
            ),
            (
                user.act(ReleaseSheet {
                    sheet,
                    field_only: true,
                }),
                dim.id(),
            ),
        ] {
            if broken {
                let e = result.unwrap_err();
                assert_eq!(e.spec().gate_reason, Some("broken_reference"), "{e:?}");
                assert_eq!(e.spec().gate_subject, Some(subject));
            } else {
                result.unwrap();
            }
        }
    };
    let edit = |second| Reshape {
        edge,
        first: Geometry::Edge,
        limit,
        second,
    };
    let select = |anchor| SelectFace {
        locator,
        dim,
        anchor,
    };
    let repair = |face| FixSelection { locator, dim, face };
    check(&user.pin().unwrap(), None);
    release(&user, false);
    assert_eq!(
        user.act(repair(original)).unwrap_err().code(),
        "HOST_UNSUPPORTED"
    );
    let pick = user.pin().unwrap().follow(original).unwrap();
    user.act(select(Some(pick))).unwrap();
    check(&user.pin().unwrap(), Some(Followed::Live(original)));
    assert_eq!(
        user.act(repair(original)).unwrap_err().code(),
        "HOST_UNSUPPORTED"
    );
    // Leave just the linked selection set on the protected branch.
    let branches = user.branches();
    let released = branches.create("released").unwrap();
    branches.switch(released).unwrap();
    user.act(Locator::edit(locator).anchor(None)).unwrap();
    let before = user.branch_head().unwrap();
    for shape in [Geometry::Split, Geometry::Suppressed] {
        let error = user.act(edit(shape)).unwrap_err();
        assert_eq!(error.spec().gate_reason, Some("broken_reference"));
        assert_eq!(error.spec().gate_subject, Some(dim.id()));
        assert_eq!(user.branch_head().unwrap(), before);
    }
    user.act(select(None)).unwrap();
    user.act(edit(Geometry::Split)).unwrap();
    check(&user.pin().unwrap(), None);
    branches.switch(MAIN).unwrap();
    user.act(edit(Geometry::Split)).unwrap();
    let mut candidates = faces(&user)[1..].to_vec();
    candidates.sort();
    assert_eq!(candidates.len(), 2);
    let child = candidates[0];
    let broken = Some(Followed::Broken { candidates });
    check(&user.pin().unwrap(), broken.clone());
    release(&user, true);
    OpsHome::new(&home).checkpoint().unwrap();
    drop(user);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let user = home.session(id).unwrap();
    check(&user.pin().unwrap(), broken.clone());
    release(&user, true);
    let clear = user.branches().create("clear-split").unwrap();
    user.branches().switch(clear).unwrap();
    user.act(select(None)).unwrap();
    check(&user.pin().unwrap(), None);
    release(&user, false);
    user.branches().switch(MAIN).unwrap();
    check(&user.pin().unwrap(), broken);
    user.act(repair(child)).unwrap();
    check(&user.pin().unwrap(), Some(Followed::Live(child)));
    release(&user, false);
    user.act(edit(Geometry::Suppressed)).unwrap();
    check(&user.pin().unwrap(), Some(Followed::Retired));
    release(&user, true);
    assert_eq!(
        user.act(repair(other)).unwrap_err().code(),
        "HOST_UNSUPPORTED"
    );
    let replace = user.branches().create("replace").unwrap();
    user.branches().switch(replace).unwrap();
    let replacement = user.pin().unwrap().follow(other).unwrap();
    user.act(select(Some(replacement))).unwrap();
    check(&user.pin().unwrap(), Some(Followed::Live(other)));
    release(&user, false);
    user.branches().switch(MAIN).unwrap();
    check(&user.pin().unwrap(), Some(Followed::Retired));
    user.act(select(None)).unwrap();
    check(&user.pin().unwrap(), None);
    release(&user, false);
}

#[test]
fn a_hidden_split_discloses_neither_sibling_names_nor_count() {
    for second in [Geometry::Split, Geometry::ThreeWaySplit] {
        let home = open(&RamDisk::new());
        let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let (_, vendor) = grant_user(&home, "vendor", &[Ability::Read], &[SUPPLIER_B]);
        let (body, edge, limit) = user.act(Start {}).unwrap();
        let pick = user.pin().unwrap().follow(faces(&user)[1]).unwrap();
        let (locator, sheet, dim) = user
            .act(Annotate {
                body,
                anchor: Some(pick),
            })
            .unwrap();
        user.act(Reshape {
            edge,
            first: Geometry::Edge,
            limit,
            second,
        })
        .unwrap();
        let Some(Followed::Broken { candidates }) = user
            .pin()
            .unwrap()
            .followed(dim, Dimension::ANCHOR)
            .unwrap()
        else {
            panic!("no split")
        };
        assert_eq!(
            candidates.len(),
            if matches!(second, Geometry::Split) {
                2
            } else {
                3
            }
        );
        let pin = vendor.pin().unwrap();
        assert!(pin.exists(dim).unwrap());
        assert_eq!(
            pin.followed(dim, Dimension::ANCHOR).unwrap(),
            Some(Followed::Withheld)
        );
        assert!(pin.broken(Dimension::ANCHOR, sheet).unwrap().is_empty());
        assert!(pin.lineage(pick).unwrap().is_none());
        assert_eq!(pin.output::<Measure>(dim).unwrap(), None);
        assert_eq!(pin.output::<Report>(dim).unwrap(), None);
        let count = 10 + candidates.len() as u64;
        assert_eq!(
            user.pin().unwrap().output::<Report>(dim).unwrap(),
            Some(count)
        );
        user.act(SelectFace {
            locator,
            dim,
            anchor: None,
        })
        .unwrap();
        assert_eq!(
            user.pin()
                .unwrap()
                .followed(dim, Dimension::ANCHOR)
                .unwrap(),
            None
        );
        let hidden = vendor.pin().unwrap();
        assert_eq!(
            hidden.followed(dim, Dimension::ANCHOR).unwrap(),
            Some(Followed::Withheld)
        );
        assert_eq!(hidden.output::<Report>(dim).unwrap(), None);
    }
}
