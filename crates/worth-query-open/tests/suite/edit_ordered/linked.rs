//! The edges and rows seen by an ordered edit belong to one attempt.
use super::super::fixture::{clock, principal, EDITOR, HOME};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey, SpatialBox, WorthAction,
    WorthEntity, WorthIndex,
};
use worth_query_host::SetProbe;
use worth_query_host::{Draft, Error, Home};
use worth_query_open::{CursorKey, ExecutionRequestPolicy, HomeConfig, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "records.book")]
pub struct Book {
    pub label: i64,
}

#[derive(WorthEntity)]
#[worth(name = "records.entry",owned_by=Book,key=number)]
pub struct Entry {
    pub number: i64,
    pub end: i64,
    pub active: bool,
    pub area: SpatialBox<2>,
    pub tags: BTreeSet<i64>,
    #[worth(sensitive)]
    pub note: i64,
}

fn entry(number: i64) -> Entry {
    Entry {
        number,
        note: 19,
        active: true,
        end: number + 2,
        area: area(i32::try_from(number).unwrap()),
        tags: BTreeSet::from([number, number + 10]),
    }
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "records.link", from = Entry, to = Entry, on_delete = detach, cross_context)]
pub struct Link;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "records.op")]
#[repr(u8)]
pub enum RecordOp {
    InScope {
        scope: ScopeKey,
    } = 1,
    InsertBook {
        label: i64,
    } = 2,
    SetBookLabel {
        book: EntityRef<Book>,
        label: i64,
    } = 3,
    InsertEntry {
        book: EntityRef<Book>,
        number: i64,
        end: i64,
        active: bool,
        area: SpatialBox<2>,
        tags: BTreeSet<i64>,
    } = 4,
    InsertEntryOnLastBook {
        number: i64,
        end: i64,
        active: bool,
        area: SpatialBox<2>,
        tags: BTreeSet<i64>,
    } = 5,
    SetEntryArea {
        entry: EntityRef<Entry>,
        area: SpatialBox<2>,
    } = 6,
    SetEntryEnd {
        entry: EntityRef<Entry>,
        end: i64,
    } = 7,
    SetEntryTags {
        entry: EntityRef<Entry>,
        tags: BTreeSet<i64>,
    } = 8,
    DeleteEntry {
        entry: EntityRef<Entry>,
    } = 9,
    RelateLink {
        from: EntityRef<Entry>,
        to: EntityRef<Entry>,
    } = 10,
    RelateEntriesByIdx {
        from_idx: u32,
        to_idx: u32,
    } = 11,
}

fn entry_op(book: EntityRef<Book>, row: Entry) -> RecordOp {
    RecordOp::InsertEntry {
        book,
        number: row.number,
        end: row.end,
        active: row.active,
        area: row.area,
        tags: row.tags,
    }
}

fn entry_on_last_op(row: Entry) -> RecordOp {
    RecordOp::InsertEntryOnLastBook {
        number: row.number,
        end: row.end,
        active: row.active,
        area: row.area,
        tags: row.tags,
    }
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.record_out",version=1,life=owner)]
pub struct RecordOut {
    pub books: worth_query_decl::BoundedVec<EntityRef<Book>, 4096>,
    pub entries: worth_query_decl::BoundedVec<EntityRef<Entry>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "records.change", writes(Book, Entry, Link))]
pub struct Change {
    pub ops: worth_query_decl::BoundedVec<RecordOp, 8192>,
}

impl Change {
    pub fn ops(ops: impl Into<Vec<RecordOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Change
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Book>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Entry>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Relation, Link>,
{
    type Made = RecordOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = RecordOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                RecordOp::InScope { scope } => {
                    d.in_scope(scope);
                }
                RecordOp::InsertBook { label } => {
                    out.books.try_push(d.insert(Book { label })?)?;
                }
                RecordOp::SetBookLabel { book, label } => d.set(book, Book::LABEL, label)?,
                RecordOp::InsertEntry {
                    book,
                    number,
                    end,
                    active,
                    area,
                    tags,
                } => {
                    out.entries.try_push(d.insert_owned(
                        book,
                        Entry {
                            number,
                            end,
                            active,
                            area,
                            tags,
                            note: 19,
                        },
                    )?)?;
                }
                RecordOp::InsertEntryOnLastBook {
                    number,
                    end,
                    active,
                    area,
                    tags,
                } => {
                    let book = *out.books.last().unwrap();
                    out.entries.try_push(d.insert_owned(
                        book,
                        Entry {
                            number,
                            end,
                            active,
                            area,
                            tags,
                            note: 19,
                        },
                    )?)?;
                }
                RecordOp::SetEntryArea { entry, area } => d.set(entry, Entry::AREA, area)?,
                RecordOp::SetEntryEnd { entry, end } => d.set(entry, Entry::END, end)?,
                RecordOp::SetEntryTags { entry, tags } => d.set(entry, Entry::TAGS, tags)?,
                RecordOp::DeleteEntry { entry } => d.delete(entry)?,
                RecordOp::RelateLink { from, to } => d.relate::<Link>(from, to)?,
                RecordOp::RelateEntriesByIdx { from_idx, to_idx } => {
                    let from = out.entries[from_idx as usize];
                    let to = out.entries[to_idx as usize];
                    d.relate::<Link>(from, to)?;
                }
            }
        }
        Ok(out)
    }
}

fn area(at: i32) -> SpatialBox<2> {
    SpatialBox::new([f64::from(at), 0.0], [f64::from(at) + 0.4, 1.0]).unwrap()
}

#[derive(WorthIndex)]
#[worth(name = "records.area", on = Entry, spatial(area))]
pub struct ByArea;
#[derive(WorthIndex)]
#[worth(name = "records.tags", on = Entry, each(tags))]
pub struct ByTag;
#[derive(WorthIndex)]
#[worth(name = "records.span", on = Entry, interval(number,end))]
pub struct BySpan;

#[derive(Clone, Default)]
pub struct RecordsHooks {
    pub home: Arc<OnceLock<Home<Records>>>,
    pub actor: Arc<OnceLock<worth_query_decl::EntityId>>,
    pub calls3: Arc<Mutex<[usize; 3]>>,
    pub calls4: Arc<Mutex<[usize; 4]>>,
    pub calls5: Arc<Mutex<[usize; 5]>>,
    pub found: Arc<Mutex<Vec<usize>>>,
    pub answers: Arc<Mutex<Vec<bool>>>,
    pub single_call: Arc<Mutex<usize>>,
    pub attempts: Arc<Mutex<usize>>,
    pub scale_calls: Arc<Mutex<[u64; 4]>>,
    pub scale_units: Arc<Mutex<u64>>,
    pub scale_subject: Arc<Mutex<Option<EntityRef<Entry>>>>,
}

#[worth_query_host::action(name = "records.adjacency_ordered", writes(Book, Entry, Link))]
pub fn adjacency_ordered(d: &mut Draft<'_, Records, AdjacencyOrdered>) -> Result<(), Error> {
    let book = d.insert(Book { label: 1 })?;
    let root = d.insert_owned(book, entry(0))?;
    let leaf = d.insert_owned(book, entry(1))?;
    d.relate::<Link>(root, leaf)?;
    d.edit_ordered(
        &[false, true],
        |view, &read| {
            let out = view.neighbors::<Link>(root, 1)?;
            assert!(!out.truncated());
            assert!(view.neighbors::<Link>(root, 0)?.truncated());
            assert!(view.neighbors::<Link>(leaf, 0)?.steps().is_empty());
            assert_eq!(view.neighbors_in::<Link>(leaf, 1)?.steps()[0].1.id()?, root);
            Ok::<_, Error>((read, out.steps()[0].1.view()?.number))
        },
        |stage, (read, n)| {
            if read {
                assert_eq!(n, 7);
            } else {
                stage.set(leaf, Entry::NUMBER, 7)?;
            }
            Ok(())
        },
    )?;
    d.delete(leaf)?;
    d.edit_ordered(
        &[()],
        |view, _| Ok(view.neighbors::<Link>(root, 0)?.truncated()),
        |_, omitted| {
            assert!(!omitted);
            Ok::<_, Error>(())
        },
    )
}

#[worth_query_host::action(
    name = "records.predicates_ordered",
    writes(Entry),
    probes(ByArea, BySpan, ByTag)
)]
pub fn predicates_ordered(
    d: &mut Draft<'_, Records, PredicatesOrdered>,
    book: EntityRef<Book>,
    id: EntityRef<Entry>,
) -> Result<(), Error> {
    use worth_query_decl::lowering::Disclosed;
    let added = d.insert_owned(book, entry(3))?;
    d.set(added, Entry::AREA, area(2))?;
    d.set(id, Entry::END, 9)?;
    d.edit_ordered(
        &[()],
        |v, _| {
            let hits = v.probe::<ByArea>(area(2))?;
            assert_eq!(hits.len(), 2);
            assert_eq!(
                hits.iter()
                    .find(|r| r.entity() == id.id())
                    .unwrap()
                    .value(Entry::NOTE)?,
                Disclosed::Withheld
            );
            assert_eq!(v.probe::<BySpan>(8)?[0].id()?, id);
            assert_eq!(v.probe::<ByTag>(SetProbe::Exact(3))?[0].id()?, added);
            assert_eq!(v.probe::<ByTag>(SetProbe::All(vec![2, 12]))?.len(), 1);
            assert_eq!(v.probe::<ByTag>(SetProbe::Any(vec![13, 12]))?.len(), 2);
            assert_eq!(v.probe::<ByTag>(SetProbe::Range(2, 3))?.len(), 2);
            Ok::<_, Error>(())
        },
        |_, ()| Ok(()),
    )
}

worth_program! {
    pub struct Records;
    name: "records",
    resources: [RecordsHooks],
    declare: [
        ByArea,
        ByTag,
        BySpan,
        Book,
        Entry,
        Change,
        AdjacencyOrdered,
        PredicatesOrdered,
        scale::ScaleStep,
        selections::HiddenSelectionStep,
        settlement::EmptyRangeStep,
        settlement::InsertedRowStep,
        settlement::DeleteLinkedStep,
        settlement::CaughtProbeRefusalStep,
        settlement::OtherBookStep,
        settlement::GridCellMoveStep,
        settlement::RemoveOmittedEdgeStep,
        Link,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Records> {
    worth_query_open::HomeBuilder::<Records>::new(RamMedia::new(disk), config())
        .provide(RecordsHooks::default())
        .open()
        .unwrap()
        .0
}

fn open_with_hooks(
    disk: &RamDisk,
    hooks: RecordsHooks,
) -> (Home<Records>, worth_query_open::OpenReport) {
    let (home, report) =
        worth_query_open::HomeBuilder::<Records>::new(RamMedia::new(disk), config())
            .provide(hooks.clone())
            .open()
            .unwrap();
    let _ = hooks.home.set(home.clone());
    (home, report)
}

fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key())
        .workers(ExecutionRequestPolicy::Automatic(2.try_into().unwrap()))
}

#[test]
fn adjacency_sees_own_writes_in_both_directions_and_marks_omissions() {
    let home = open(&RamDisk::new());
    let actor = principal(&home, "writer", EDITOR);
    let editor = home.session(actor).unwrap();
    editor.act(AdjacencyOrdered {}).unwrap();
}

#[test]
fn predicates_use_prefix_membership_and_disclose_only_visible_hits() {
    use super::super::fixture::{grant, EDITED_ELSEWHERE};
    use worth_query_decl::Ability;
    use worth_query_host::GrantTarget;
    let home = open(&RamDisk::new());
    let actor = principal(&home, "writer", EDITOR);
    let writer = home.session(actor).unwrap();
    let hidden = EDITED_ELSEWHERE[0];
    grant(&home, ("other", actor), EDITOR, GrantTarget::Scope(hidden));
    let seeded = writer
        .act(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(2)),
            RecordOp::InScope { scope: hidden },
            RecordOp::InsertBook { label: 2 },
            entry_on_last_op(entry(2)),
        ]))
        .unwrap();
    let (id, book) = (seeded.entries[0], seeded.books[0]);
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    home.session(reader)
        .unwrap()
        .act(PredicatesOrdered { book, id })
        .unwrap();
}

mod invariants;
mod neighbors;
mod postings;
mod rule;
mod scale;
mod selections;
mod settlement;
