//! Recovery preserves settled projections, including incomplete keys, and
//! refuses a different interpretation of the same projected aspect.

use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::lowering::Declares;
use worth_query_decl::{
    __macro::Member, lowering::ProgramParts, lowering::ProgramScope, worth_program,
    BranchAuthorization, EntityId, EntityRef, RebacPolicy, WorthIndex, WorthProgram,
};
use worth_query_host::{Acted, Error, Home, Run, SnapshotRead};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, RamDisk, RamMedia};

use super::{
    clock, edit, found, insert, insert_slot_op, is_unique_refusal, principal, slate_on, slot,
    stabbed, Badge, EditSlate, Slate, SlateOp, Slot, Spans, Texts, EDITOR, HOME,
};

fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

fn assert_incompatible(refusal: Option<Error>) {
    assert!(
        matches!(&refusal, Some(__e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible index or derived declarations")),
        "expected changed projection refusal, got {refusal:?}"
    );
}

// Same names, tables, positions, synthetic outputs and field offsets.
// Only the order of the fields feeding one projection changes.
#[derive(WorthIndex)]
#[worth(name = "slate.spans", on = Slot, interval(end, start))]
pub struct ReversedSpans;

#[derive(WorthIndex)]
#[worth(name = "slate.texts", on = Slot, bm25(body, title))]
pub struct ReversedTexts;

worth_program! {
    pub struct ChangedSpan;
    name: "slate.core",


    declare: [ReversedSpans, Texts, Slot, Badge, EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ChangedText;
    name: "slate.core",


    declare: [Spans, ReversedTexts, Slot, Badge, EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn check_projection_sources(checkpoint: bool) {
    let disk = RamDisk::new();
    let (home, session) = slate_on(&disk, "before");
    let row = insert(&session, slot(10, 20, "alpha", "beta"));
    let reader = session.principal();
    if checkpoint {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        edit(&session, vec![SlateOp::SetSlotEnd { row, value: 30 }]).unwrap();
    }
    drop(session);
    drop(home);
    disk.crash();

    for refusal in [
        worth_query_open::HomeBuilder::<ChangedSpan>::new(RamMedia::new(&disk), config())
            .open()
            .err(),
        worth_query_open::HomeBuilder::<ChangedText>::new(RamMedia::new(&disk), config())
            .open()
            .err(),
    ] {
        assert_incompatible(refusal);
    }
    let (home, report) =
        worth_query_open::HomeBuilder::<Slate>::new(RamMedia::new(&disk), config())
            .open()
            .unwrap();
    assert_eq!(report.from_checkpoint, checkpoint);
    assert!(report.replayed > 0);
    let session = home.session(reader).unwrap();
    assert_eq!(stabbed(&session, 15), [row.id()]);
    assert_eq!(stabbed(&session, 25).is_empty(), !checkpoint);
    assert_eq!(found(&session, "beta"), [row.id()]);
    edit(&session, vec![SlateOp::SetSlotStart { row, value: 16 }]).unwrap();
    assert!(stabbed(&session, 15).is_empty());
}

// Changing only D keeps both the Bytes field aspect and the positional
// six-corner projection at the same IDs.
macro_rules! regions {
    ($module:ident, $axes:literal) => {
        mod $module {
            use worth_query_decl::{
                worth_program, BranchAuthorization, EntityRef, RebacPolicy, SpatialBox,
                WorthEntity, WorthIndex,
            };
            use worth_query_host::{Draft, Error};

            #[derive(WorthEntity)]
            #[worth(name = "map.region")]
            pub struct Region {
                pub area: SpatialBox<$axes>,
            }

            #[derive(WorthIndex)]
            #[worth(name = "map.area", on = Region, spatial(area))]
            pub struct Area;

            #[worth_query_host::action(name = "map.edit", writes(Region))]
            pub fn edit(
                w: &mut Draft<'_, Regions, Edit>,
                area: SpatialBox<$axes>,
            ) -> Result<EntityRef<Region>, Error> {
                w.insert(Region { area })
            }

            worth_program! {
                        pub struct Regions;
                        name: "map.core",


            declare: [Area, Region, Edit],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
                    }
        }
    };
}
regions!(plane, 2);
regions!(space, 3);

fn check_spatial_axes(checkpoint: bool) {
    use worth_query_decl::SpatialBox;

    let disk = RamDisk::new();
    let open = || {
        worth_query_open::HomeBuilder::<plane::Regions>::new(RamMedia::new(&disk), config())
            .open()
            .unwrap()
    };
    let (home, _) = open();
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let (row, _) = editor
        .act(Run::fresh(plane::Edit {
            area: SpatialBox::new([0.0; 2], [1.0; 2]).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    drop(editor);
    let probe = SpatialBox::new([-1.0; 2], [2.0; 2]).unwrap();
    let check_hit = |home: &Home<plane::Regions>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let hits = pin.probe::<plane::Area>(probe).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entity(), row.id());
    };
    check_hit(&home);
    if checkpoint {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    }
    drop(home);
    disk.crash();

    assert_incompatible(
        worth_query_open::HomeBuilder::<space::Regions>::new(RamMedia::new(&disk), config())
            .open()
            .err(),
    );
    let (home, report) = open();
    assert_eq!(report.from_checkpoint, checkpoint);
    assert_eq!(report.replayed == 0, checkpoint);
    check_hit(&home);
}

// Keep even the nonempty index and producer layouts identical.
struct Foreign;
struct Upgrade;

impl ProgramScope for Foreign {
    const OWN: ProgramParts = Slate::PARTS;
    type Declared = <Slate as ProgramScope>::Declared;
    type Kind = worth_query_decl::__macro::ScopeKind<true>;
    type Parts = (((Member<Self>,),),);
    type ResourceSlots = ();
    type Resources = ();
    fn finalize_resources(_: Self::ResourceSlots) -> Result<Self::Resources, &'static str> {
        Ok(())
    }
}

impl WorthProgram for Foreign {
    const NAME: &'static str = "slate.other";
    const VERSION: u16 = Slate::VERSION;

    fn authorization() -> BranchAuthorization {
        Slate::authorization()
    }
}

impl ProgramScope for Upgrade {
    const OWN: ProgramParts = Slate::PARTS;
    type Declared = <Slate as ProgramScope>::Declared;
    type Kind = worth_query_decl::__macro::ScopeKind<true>;
    type Parts = (((Member<Self>,),),);
    type ResourceSlots = ();
    type Resources = ();
    fn finalize_resources(_: Self::ResourceSlots) -> Result<Self::Resources, &'static str> {
        Ok(())
    }
}

impl WorthProgram for Upgrade {
    const NAME: &'static str = Slate::NAME;
    const VERSION: u16 = Slate::VERSION + 1;

    fn authorization() -> BranchAuthorization {
        Slate::authorization()
    }
}

fn assert_foreign(error: Error) {
    assert_eq!(error.spec().code, "REL_SCHEMA");
    assert!(
        matches!(worth_query_runtime::error_inner(&error), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(&**inner, worth_relational::Error::Schema("incompatible program name")))
    );
}

fn check_program_name(checkpoint: bool, tail: bool) {
    use super::super::directory_open::{image, in_directory};
    use worth_query_host::PrincipalStatus;
    use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};

    let directory = format!("program-{checkpoint}-{tail}");
    in_directory(&directory, |path| {
        let (home, created) =
            worth_query_open::HomeBuilder::<Slate>::directory(path, CreateOnly, config())
                .open()
                .unwrap();
        let owner = principal(&home, "owner", EDITOR);
        let session = home.session(owner).unwrap();
        let row = insert(&session, slot(10, 20, "kept", "data"));
        if checkpoint {
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        }
        if tail {
            edit(&session, vec![SlateOp::SetSlotEnd { row, value: 30 }]).unwrap();
        }
        let foreign = || {
            worth_query_open::HomeBuilder::<Foreign>::directory(path, ExistingOnly, config())
                .open()
                .err()
                .expect("foreign program opened")
        };
        let held = image(path);
        assert_eq!(foreign().spec().code, "STORE_WRITER_LOCKED");
        assert!(held == image(path));
        drop((session, home));
        let stale = path.join("pages/index-unpublished");
        if checkpoint {
            std::fs::write(&stale, b"pending repair").unwrap();
        }
        let before = image(path);
        for _ in 0..2 {
            assert_foreign(foreign());
            assert!(before == image(path));
            assert_incompatible(
                worth_query_open::HomeBuilder::<ChangedSpan>::directory(
                    path,
                    ExistingOnly,
                    config(),
                )
                .open()
                .err(),
            );
            assert!(before == image(path));
        }

        let (home, report) =
            worth_query_open::HomeBuilder::<Slate>::directory(path, ExistingOnly, config())
                .open()
                .unwrap();
        assert!(!report.created);
        assert_eq!(report.epoch, created.epoch + 1);
        assert_eq!(report.from_checkpoint, checkpoint);
        assert_eq!(report.replayed > 0, !checkpoint || tail);
        assert!(!stale.exists());
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .governance()
                .find_principal(b"owner")
                .unwrap(),
            (owner, PrincipalStatus::Active)
        );
        let reader = home.session(owner).unwrap();
        assert_eq!(found(&reader, "kept"), [row.id()]);
        assert_eq!(stabbed(&reader, 15), [row.id()]);
        assert_eq!(stabbed(&reader, 25).is_empty(), !tail);
    });
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "slate.next", from = Slot, to = Slot)]
pub struct Next;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "slate.award", from = Slot, to = Badge)]
pub struct Award;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "slate.schedule", question = EntityRef<Slot>, output = bool, reads(Slot::START, Badge::HOLDER), outgoing(Next, Award))]
pub struct Schedule;

worth_program! {
    pub struct Calendar;
    name: "slate.core",




    declare: [Spans, Texts, Slot, Badge, EditSlate, Schedule, Next, Award],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Reordered;
    name: "slate.core",




    declare: [Texts, Spans, Badge, Slot, EditSlate, Schedule, Award, Next],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn seed_calendar(home: &Home<Calendar>) -> (EntityId, EntityRef<Slot>) {
    let who = principal(home, "owner", EDITOR);
    let (out, _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(EditSlate {
            ops: worth_query_decl::BoundedVec::new(vec![insert_slot_op(slot(
                10, 20, "kept", "data",
            ))])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    (who, out.slots[0])
}

fn scheduled<P>(home: HomeBuilder<P>) -> HomeBuilder<P>
where
    P: WorthProgram
        + Declares<worth_query_decl::lowering::Producer, Schedule>
        + Declares<worth_query_decl::lowering::Relation, Next>
        + Declares<worth_query_decl::lowering::Relation, Award>,
{
    home.bind_recipe::<Schedule>(|c, slot| {
        Ok(c.neighbor_ids::<Next>(*slot, 1)?.is_empty()
            && c.neighbor_ids::<Award>(*slot, 1)?.is_empty())
    })
}

#[derive(WorthIndex)]
#[worth(name = "slate.ranges", on = Slot, interval(start, end))]
pub struct Ranges;

worth_program! {
    pub struct RenamedSpan;
    name: "slate.core",


    declare: [Ranges, Texts, Slot, Badge, EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// Both widths use a UInt aspect. A second name on the same field also
// leaves the physical tree unchanged.
#[derive(worth_query_decl::WorthEntity)]
#[worth(name = "meter.reading")]
pub struct Wide {
    #[worth(index(ordered))]
    pub count: u64,
}

#[derive(worth_query_decl::WorthEntity)]
#[worth(name = "meter.reading")]
pub struct Narrow {
    #[worth(index(ordered))]
    pub count: u32,
}

#[derive(WorthIndex)]
#[worth(name = "meter.by_count", on = Wide, ordered(count))]
pub struct ByCount;

worth_program! {
    pub struct Readings;
    name: "meter.core",

    declare: [Wide],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct NarrowReadings;
    name: "meter.core",

    declare: [Narrow],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ExtraIndex;
    name: "meter.core",

    declare: [ByCount, Wide],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

mod persisted_keys;
