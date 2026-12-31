use super::*;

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
    entities: [Slot, Badge],
    relations: [Next, Award],
    recipes: [Schedule],
    indexes: [Spans, Texts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Reordered;
    name: "slate.core",
    entities: [Badge, Slot],
    relations: [Award, Next],
    recipes: [Schedule],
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
    use crate::suite::directory_open::{in_directory, layout_digest};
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
            .probe::<Spans>(&IndexProbe::Stab(worth_query_decl::lowering::Value::Int(
                15,
            )))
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
#[worth(name = "slate.ranges", on = Slot, interval(start, end))]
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
    use crate::suite::directory_open::{image, in_directory};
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

#[derive(WorthManagedIndex)]
#[worth(name = "meter.by_count", on = Wide, ordered(count))]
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
