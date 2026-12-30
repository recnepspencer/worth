//! Recovery preserves settled projections, including incomplete keys, and
//! refuses a different interpretation of the same projected aspect.

use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, EntityRef, Member, ProgramParts, ProgramScope,
    RebacPolicy, WorthManagedIndex, WorthMultikeyIndex, WorthProgram,
};
use worth_query_host::{
    Acted, CursorKey, EntityId, Error, Home, HomeBuilder, HomeConfig, IndexProbe, RamDisk,
    RamMedia, Run,
};

use super::{
    clock, edit, found, insert, is_unique_refusal, principal, slate_on, slot, stabbed, Badge,
    EditSlate, Slate, Slot, Spans, Texts, EDITOR, HOME,
};

fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

fn assert_incompatible(refusal: Option<Error>) {
    assert!(
        matches!(&refusal, Some(Error::Relational(inner))
        if matches!(&**inner, worth_relational::Error::Schema("incompatible index or derived declarations"))),
        "expected changed projection refusal, got {refusal:?}"
    );
}

#[test]
fn a_key_left_incomplete_across_a_checkpoint_is_claimed_once_completed() {
    let disk = RamDisk::new();
    let (home, session) = slate_on(&disk, "before");
    let row = insert(
        &session,
        Slot {
            a: Some(1),
            ..slot(0, 1, "row", "kept")
        },
    );
    drop(session);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (_home, session) = slate_on(&disk, "after");
    edit(&session, |w| w.set(row, Slot::B, Some(2))).unwrap();
    let refused = edit(&session, |w| {
        w.insert(Slot {
            a: Some(1),
            b: Some(2),
            ..slot(2, 3, "twin", "row")
        })
    })
    .unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
}

// Same names, tables, positions, synthetic outputs and field offsets.
// Only the order of the fields feeding one projection changes.
#[derive(WorthManagedIndex)]
#[worth(index = "slate.spans", on = Slot, interval(end, start))]
pub struct ReversedSpans;

#[derive(WorthMultikeyIndex)]
#[worth(index = "slate.texts", on = Slot, bm25(body, title))]
pub struct ReversedTexts;

worth_program! {
    pub struct ChangedSpan;
    name: "slate.core",
    entities: [Slot, Badge],
    indexes: [ReversedSpans, Texts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ChangedText;
    name: "slate.core",
    entities: [Slot, Badge],
    indexes: [Spans, ReversedTexts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn check_projection_sources(checkpoint: bool) {
    let disk = RamDisk::new();
    let (home, session) = slate_on(&disk, "before");
    let row = insert(&session, slot(10, 20, "alpha", "beta"));
    let reader = session.principal();
    if checkpoint {
        home.checkpoint().unwrap();
        edit(&session, |w| w.set(row, Slot::END, 30)).unwrap();
    }
    drop(session);
    drop(home);
    disk.crash();

    for refusal in [
        Home::<ChangedSpan>::open(RamMedia::new(&disk), config()).err(),
        Home::<ChangedText>::open(RamMedia::new(&disk), config()).err(),
    ] {
        assert_incompatible(refusal);
    }
    let (home, report) = Home::<Slate>::open(RamMedia::new(&disk), config()).unwrap();
    assert_eq!(report.from_checkpoint, checkpoint);
    assert!(report.replayed > 0);
    let session = home.session(reader).unwrap();
    assert_eq!(stabbed(&session, 15), [row.id()]);
    assert_eq!(stabbed(&session, 25).is_empty(), !checkpoint);
    assert_eq!(found(&session, "beta"), [row.id()]);
    edit(&session, |w| w.set(row, Slot::START, 16)).unwrap();
    assert!(stabbed(&session, 15).is_empty());
}

#[test]
fn wal_only_reopen_binds_ordered_projection_sources() {
    check_projection_sources(false);
}

#[test]
fn checkpoint_with_tail_binds_ordered_projection_sources() {
    check_projection_sources(true);
}

// Changing only D keeps both the Bytes field aspect and the positional
// six-corner projection at the same IDs.
macro_rules! regions {
    ($module:ident, $axes:literal) => {
        mod $module {
            use worth_query_decl::{
                worth_program, BranchAuthorization, RebacPolicy, SpatialBox, WorthAction,
                WorthMultikeyIndex, WorthSchema,
            };

            #[derive(WorthSchema)]
            #[worth(entity = "map.region")]
            pub struct Region {
                pub area: SpatialBox<$axes>,
            }

            #[derive(WorthMultikeyIndex)]
            #[worth(index = "map.area", on = Region, spatial(area))]
            pub struct Area;

            #[derive(WorthAction)]
            #[worth(action = "map.edit", writes(Region))]
            pub struct Edit {}

            worth_program! {
                pub struct Regions;
                name: "map.core",
                entities: [Region],
                indexes: [Area],
                actions: [Edit],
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
    let open = || Home::<plane::Regions>::open(RamMedia::new(&disk), config()).unwrap();
    let (home, _) = open();
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let (row, _) = editor
        .act::<plane::Edit, _>(Run::Fresh, who, None, |w| {
            w.insert(plane::Region {
                area: SpatialBox::new([0.0; 2], [1.0; 2]).unwrap(),
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    drop(editor);
    let probe = IndexProbe::overlapping(SpatialBox::new([-1.0; 2], [2.0; 2]).unwrap()).unwrap();
    let check_hit = |home: &Home<plane::Regions>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let hits = pin.probe::<plane::Area>(&probe).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entity(), row.id());
    };
    check_hit(&home);
    if checkpoint {
        home.checkpoint().unwrap();
    }
    drop(home);
    disk.crash();

    assert_incompatible(Home::<space::Regions>::open(RamMedia::new(&disk), config()).err());
    let (home, report) = open();
    assert_eq!(report.from_checkpoint, checkpoint);
    assert_eq!(report.replayed == 0, checkpoint);
    check_hit(&home);
}

#[test]
fn wal_only_reopen_binds_spatial_axes() {
    check_spatial_axes(false);
}

#[test]
fn checkpoint_reopen_binds_spatial_axes() {
    check_spatial_axes(true);
}

// Keep even the nonempty index and producer layouts identical.
struct Foreign;
struct Upgrade;

impl ProgramScope for Foreign {
    const OWN: ProgramParts = Slate::PARTS;
    type Declared = <Slate as ProgramScope>::Declared;
    type Kind = worth_query_decl::ScopeKind<true>;
    type Parts = (((Member<Self>,),),);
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
    type Kind = worth_query_decl::ScopeKind<true>;
    type Parts = (((Member<Self>,),),);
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
    assert!(matches!(&error, Error::Relational(inner)
        if matches!(&**inner, worth_relational::Error::Schema("incompatible program name"))));
}

fn check_program_name(checkpoint: bool, tail: bool) {
    use super::super::directory_open::{image, in_directory};
    use worth_query_host::{
        DirectoryMode::{CreateOnly, ExistingOnly},
        PrincipalStatus,
    };

    let directory = format!("program-{checkpoint}-{tail}");
    in_directory(&directory, |path| {
        let (home, created) = Home::<Slate>::directory(path, CreateOnly, config())
            .open()
            .unwrap();
        let owner = principal(&home, "owner", EDITOR);
        let session = home.session(owner).unwrap();
        let row = insert(&session, slot(10, 20, "kept", "data"));
        if checkpoint {
            home.checkpoint().unwrap();
        }
        if tail {
            edit(&session, |w| w.set(row, Slot::END, 30)).unwrap();
        }
        let foreign = || {
            Home::<Foreign>::directory(path, ExistingOnly, config())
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
                Home::<ChangedSpan>::directory(path, ExistingOnly, config())
                    .open()
                    .err(),
            );
            assert!(before == image(path));
        }

        let (home, report) = Home::<Slate>::directory(path, ExistingOnly, config())
            .open()
            .unwrap();
        assert!(!report.created);
        assert_eq!(report.epoch, created.epoch + 1);
        assert_eq!(report.from_checkpoint, checkpoint);
        assert_eq!(report.replayed > 0, !checkpoint || tail);
        assert!(!stale.exists());
        assert_eq!(
            home.governance().find_principal(b"owner").unwrap(),
            (owner, PrincipalStatus::Active)
        );
        let reader = home.session(owner).unwrap();
        assert_eq!(found(&reader, "kept"), [row.id()]);
        assert_eq!(stabbed(&reader, 15), [row.id()]);
        assert_eq!(stabbed(&reader, 25).is_empty(), !tail);
    });
}

#[test]
fn wal_binds_program_name_before_epoch_reservation() {
    check_program_name(false, false);
}

#[test]
fn checkpoint_binds_program_name_before_repair() {
    check_program_name(true, false);
}

#[test]
fn checkpoint_with_tail_binds_program_name_before_repair() {
    check_program_name(true, true);
}

#[test]
fn a_fork_keeps_the_program_name_but_allows_a_compatible_program_version() {
    use worth_query_host::HomeId;

    let (home, session) = super::slate();
    let row = insert(&session, slot(10, 20, "kept", "data"));
    let disk = RamDisk::new();
    let fork_config = || {
        HomeConfig::new(
            HomeId::from_bytes([43; 16]),
            clock(),
            CursorKey::new([7; 32]),
        )
    };
    let media = || RamMedia::new(&disk);
    drop(home.environment_fork(media(), fork_config()).unwrap());
    assert_foreign(
        Home::<Foreign>::open(media(), fork_config())
            .err()
            .expect("foreign fork"),
    );
    let (upgraded, report) = Home::<Upgrade>::open(media(), fork_config()).unwrap();
    assert!(report.from_checkpoint);
    upgraded.checkpoint().unwrap();
    drop(upgraded);
    let (original, _) = Home::<Slate>::open(media(), fork_config()).unwrap();
    let reader = original.session(session.principal()).unwrap();
    assert_eq!(stabbed(&reader, 15), [row.id()]);
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(relation = "slate.next", from = Slot, to = Slot)]
pub struct Next;

#[derive(worth_query_decl::WorthSchema)]
#[worth(relation = "slate.award", from = Slot, to = Badge)]
pub struct Award;

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer = "slate.schedule", evaluation = fresh, question = EntityRef<Slot>, output = bool, reads(Slot::START, Badge::HOLDER), outgoing(Next, Award))]
pub struct Schedule;

worth_program! {
    pub struct Calendar;
    name: "slate.core",
    entities: [Slot, Badge],
    relations: [Next, Award],
    producers: [Schedule],
    indexes: [Spans, Texts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Reordered;
    name: "slate.core",
    entities: [Badge, Slot],
    relations: [Award, Next],
    producers: [Schedule],
    indexes: [Texts, Spans],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn seed_calendar(home: &Home<Calendar>) -> (EntityId, EntityRef<Slot>) {
    let who = principal(home, "owner", EDITOR);
    let (row, _) = home
        .session(who)
        .unwrap()
        .act::<EditSlate, _>(Run::Fresh, who, None, |w| {
            w.insert(slot(10, 20, "kept", "data"))
        })
        .and_then(Acted::executed)
        .unwrap();
    (who, row)
}

#[test]
fn permuted_declarations_reopen_the_same_directory_and_read_both_indexes() {
    use super::super::directory_open::{in_directory, layout_digest};
    use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};
    in_directory("permuted-declarations", |path| {
        let created = Home::<Calendar>::directory(path, CreateOnly, config());
        let (home, created) = scheduled(created).open().unwrap();
        let (who, row) = seed_calendar(&home);
        home.checkpoint().unwrap();
        let original = layout_digest(path, home.storage(), 1);
        drop(home);

        let reordered = Home::<Reordered>::directory(path, ExistingOnly, config());
        let (home, report) = scheduled(reordered).open().unwrap();
        assert!(report.from_checkpoint && !report.created);
        assert_eq!(layout_digest(path, home.storage(), 2), original);
        assert_eq!(report.epoch, created.epoch + 1);
        let pin = home.session(who).unwrap().pin().unwrap();
        let spans = pin
            .probe::<Spans>(&IndexProbe::Stab(worth_query_host::Value::Int(15)))
            .unwrap();
        let texts = pin.search::<Texts>(&["kept"], 10).unwrap();
        assert_eq!(
            spans.iter().map(|hit| hit.entity()).collect::<Vec<_>>(),
            [row.id()]
        );
        assert_eq!(
            texts
                .iter()
                .map(|hit| hit.row().entity())
                .collect::<Vec<_>>(),
            [row.id()]
        );
    });
}

fn scheduled<P>(home: HomeBuilder<P>) -> HomeBuilder<P>
where
    P: WorthProgram
        + Declares<worth_query_decl::Producer, Schedule>
        + Declares<worth_query_decl::Relation, Next>
        + Declares<worth_query_decl::Relation, Award>,
{
    home.recipe::<Schedule>(|c, slot| {
        Ok(c.neighbors::<Next>(*slot, 1)?.is_empty() && c.neighbors::<Award>(*slot, 1)?.is_empty())
    })
}

#[test]
fn reordering_relations_preserves_a_durable_answer_that_reads_them() {
    let disk = RamDisk::new();
    let home = scheduled(Home::<Calendar>::builder(RamMedia::new(&disk), config()))
        .open()
        .unwrap()
        .0;
    let (who, row) = seed_calendar(&home);
    let pin = home.session(who).unwrap().pin().unwrap();
    assert!(home.save::<Schedule>(&pin, row).unwrap());
    drop((pin, home));
    let home = scheduled(Home::<Reordered>::builder(RamMedia::new(&disk), config()))
        .open()
        .unwrap()
        .0;
    let pin = home.session(who).unwrap().pin().unwrap();
    let ask = || pin.once::<Schedule>(row).unwrap();
    assert_eq!(runs::<_, Schedule, _>(&home, &pin, ask), (true, 0));
}

#[derive(WorthManagedIndex)]
#[worth(index = "slate.ranges", on = Slot, interval(start, end))]
pub struct Ranges;

worth_program! {
    pub struct RenamedSpan;
    name: "slate.core",
    entities: [Slot, Badge],
    indexes: [Ranges, Texts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn renaming_an_index_in_place_refuses_directory_reopen() {
    use super::super::directory_open::{image, in_directory};
    use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};

    in_directory("renamed-index", |path| {
        drop(
            Home::<Slate>::directory(path, CreateOnly, config())
                .open()
                .unwrap(),
        );
        let before = image(path);
        assert_incompatible(
            Home::<RenamedSpan>::directory(path, ExistingOnly, config())
                .open()
                .err(),
        );
        assert!(before == image(path));
    });
}

// Both widths use a UInt aspect. A second name on the same field also
// leaves the physical tree unchanged.
#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "meter.reading")]
pub struct Wide {
    #[worth(index(ordered))]
    pub count: u64,
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "meter.reading")]
pub struct Narrow {
    #[worth(index(ordered))]
    pub count: u32,
}

#[derive(WorthManagedIndex)]
#[worth(index = "meter.by_count", on = Wide, ordered(count))]
pub struct ByCount;

worth_program! {
    pub struct Readings;
    name: "meter.core", entities: [Wide],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct NarrowReadings;
    name: "meter.core", entities: [Narrow],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ExtraIndex;
    name: "meter.core", entities: [Wide], indexes: [ByCount],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn unchanged_physical_slots_still_bind_key_types_and_shared_index_names() {
    let disk = RamDisk::new();
    let media = || RamMedia::new(&disk);
    drop(Home::<Readings>::open(media(), config()).unwrap());
    assert_incompatible(Home::<NarrowReadings>::open(media(), config()).err());
    assert_incompatible(Home::<ExtraIndex>::open(media(), config()).err());
    drop(Home::<Readings>::open(media(), config()).unwrap());
}
