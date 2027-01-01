//! The same release action guards future class additions, including
//! nested children, relation payloads and movements without a new commit.

use super::fixture::{config, principal, OWNER};
use super::lean_vectors::{definition, items, vector};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, worth_program, BoundedString, BranchAuthorization,
    EntityId, EntityRef, ProgramDecl, RebacPolicy, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Draft, EntityName, Error, Home, Session, MAIN};
use worth_query_open::{MergePosture, RamDisk, RamMedia};
use worth_query_ops::{NameInput, NamingBatch, OpsDraftAdvancedExt, OpsDraftExt};
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[derive(Clone, Copy, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "catalog.state")]
#[repr(u8)]
pub enum ItemState {
    Draft = 1,
    Released = 2,
}

#[derive(WorthEntity)]
#[worth(name = "catalog.item", frozen_when(STATE = ItemState::Released))]
pub struct Item {
    pub state: ItemState,
    pub revision: u32,
}

#[derive(WorthEntity)]
#[worth(name = "catalog.section", disclosed_with = Item)]
pub struct Section {
    pub item: EntityRef<Item>,
}

#[derive(WorthEntity)]
#[worth(name = "catalog.note", disclosed_with = Section)]
pub struct Note {
    pub section: EntityRef<Section>,
    pub number: u32,
}

#[derive(WorthEntity)]
#[worth(name = "catalog.analysis")]
pub struct Analysis {
    #[worth(weak_ref = "item analysed at submission")]
    pub item: EntityRef<Item>,
    pub score: u32,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "catalog.cites", from = Note, to = Analysis)]
pub struct Cites;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "catalog.uses", from = Analysis, to = Item)]
pub struct Uses;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "catalog.rating", from = Item, to = Analysis, identifiable)]
pub struct Rating {
    pub score: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "catalog.roles")]
#[repr(u16)]
pub enum Role {
    Part = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "catalog.ordinal", role = Role)]
pub struct Ordinal {
    index: u32,
}

#[derive(WorthNamingScheme)]
#[worth(name = "catalog.sections", entity = Section, role = Role, split(Part = Ordinal))]
pub struct Sections;

#[derive(WorthNamingScheme)]
#[worth(name = "catalog.notes", entity = Note, role = Role)]
pub struct Notes;

#[derive(WorthEntity)]
#[worth(name = "catalog.finish", owned_by = Item, key = slot)]
pub struct Finish {
    pub slot: u16,
}

#[derive(WorthEntity)]
#[worth(name = "catalog.look", owned_by = Finish, key = slot)]
pub struct Look {
    pub slot: u16,
    pub gloss: u16,
}

#[derive(Clone, Default)]
pub struct CatalogHooks {
    pub attempts: Arc<AtomicUsize>,
    pub release_on_first: Arc<Mutex<Option<(Home<Catalog>, EntityId, EntityRef<Item>)>>>,
    pub names: Arc<Mutex<BTreeMap<u32, EntityName>>>,
}

#[worth_query_host::action(
    ephemeral,
    name = "catalog.create_rows",
    writes(Item, Section, Note, Analysis)
)]
pub fn create_rows(w: &mut Draft<'_, Catalog, CreateRows>) -> Result<Rows, Error> {
    let item = w.insert(Item {
        state: ItemState::Draft,
        revision: 1,
    })?;
    let section = w.insert(Section { item })?;
    let note = w.insert(Note { section, number: 1 })?;
    let analysis = w.insert(Analysis { item, score: 5 })?;
    Ok(Rows {
        item,
        section,
        note,
        analysis,
    })
}

#[worth_query_host::action(name = "catalog.set_state", writes(Item))]
pub fn set_state(
    w: &mut Draft<'_, Catalog, SetState>,
    item: EntityRef<Item>,
    value: ItemState,
) -> Result<(), Error> {
    w.set(item, Item::STATE, value)
}

#[worth_query_host::action(name = "catalog.edit_and_release", writes(Item, Note))]
pub fn edit_and_release(
    w: &mut Draft<'_, Catalog, EditAndRelease>,
    item: EntityRef<Item>,
    note: EntityRef<Note>,
    number: u32,
) -> Result<(), Error> {
    w.set(note, Note::NUMBER, number)?;
    w.set(item, Item::STATE, ItemState::Released)
}

#[worth_query_host::action(name = "catalog.thaw_and_edit", writes(Item, Note))]
pub fn thaw_and_edit(
    w: &mut Draft<'_, Catalog, ThawAndEdit>,
    item: EntityRef<Item>,
    note: EntityRef<Note>,
    number: u32,
    refreeze: bool,
) -> Result<(), Error> {
    w.set(item, Item::STATE, ItemState::Draft)?;
    w.set(note, Note::NUMBER, number)?;
    if refreeze {
        w.set(item, Item::STATE, ItemState::Released)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "catalog.set_note_number", writes(Note), with = CatalogHooks)]
pub fn set_note_number(
    w: &mut Draft<'_, Catalog, SetNoteNumber>,
    hooks: &CatalogHooks,
    note: EntityRef<Note>,
    number: u32,
    race: bool,
) -> Result<(), Error> {
    if race && hooks.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
        let trigger = hooks.release_on_first.lock().unwrap().clone();
        if let Some((home, who, item)) = trigger {
            let releaser = home.session(who).unwrap();
            state(&releaser, item, ItemState::Released);
        }
    }
    w.set(note, Note::NUMBER, number)
}

#[worth_query_host::action(name = "catalog.relate_cites", writes(Cites))]
pub fn relate_cites(
    w: &mut Draft<'_, Catalog, RelateCites>,
    note: EntityRef<Note>,
    analysis: EntityRef<Analysis>,
) -> Result<(), Error> {
    w.relate::<Cites>(note, analysis)
}

#[worth_query_host::action(name = "catalog.set_analysis_score", writes(Analysis))]
pub fn set_analysis_score(
    w: &mut Draft<'_, Catalog, SetAnalysisScore>,
    analysis: EntityRef<Analysis>,
    score: u32,
) -> Result<(), Error> {
    w.set(analysis, Analysis::SCORE, score)
}

#[worth_query_host::action(ephemeral,name = "catalog.setup_names", writes(Note, Section), with = CatalogHooks)]
pub fn setup_names(
    w: &mut Draft<'_, Catalog, SetupNames>,
    hooks: &CatalogHooks,
    note: EntityRef<Note>,
    section: EntityRef<Section>,
) -> Result<(EntityName, EntityName, EntityRef<Note>), Error> {
    let named = w.name_entity(note, "catalog.notes", b"first")?.0;
    let parent = w.name_entity(section, "catalog.sections", b"parent")?.0;
    let unnamed = w.insert(Note { section, number: 2 })?;
    let mut map = hooks.names.lock().unwrap();
    map.insert(1, named);
    map.insert(2, parent);
    Ok((named, parent, unnamed))
}

#[worth_query_host::action(ephemeral,name = "catalog.name_two_notes", writes(Note), with = CatalogHooks)]
pub fn name_two_notes(
    w: &mut Draft<'_, Catalog, NameTwoNotes>,
    hooks: &CatalogHooks,
    first_note: EntityRef<Note>,
    second_note: EntityRef<Note>,
) -> Result<(EntityName, EntityName), Error> {
    let first = w.name_entity(first_note, "catalog.notes", b"first")?.0;
    let second = w.name_entity(second_note, "catalog.notes", b"second")?.0;
    let mut map = hooks.names.lock().unwrap();
    map.insert(10, first);
    map.insert(11, second);
    Ok((first, second))
}

#[worth_query_host::action(name = "catalog.preserve_name", writes(Note, Section), with = CatalogHooks)]
pub fn preserve_name(
    w: &mut Draft<'_, Catalog, PreserveName>,
    hooks: &CatalogHooks,
    slot: u32,
    target_bytes: worth_query_decl::InlineBytes<16>,
) -> Result<(), Error> {
    let existing = *hooks.names.lock().unwrap().get(&slot).unwrap();
    let target = EntityId::from_le_bytes(target_bytes.as_bytes().try_into().unwrap());
    let mut batch = NamingBatch::new();
    batch.preserve(NameInput::Existing(existing), target);
    w.rename::<Note>(&batch)?;
    Ok(())
}

#[worth_query_host::action(name = "catalog.absorb_names", writes(Note), with = CatalogHooks)]
pub fn absorb_names(
    w: &mut Draft<'_, Catalog, AbsorbNames>,
    hooks: &CatalogHooks,
    first_slot: u32,
    second_slot: u32,
    target: EntityRef<Note>,
) -> Result<(), Error> {
    let map = hooks.names.lock().unwrap();
    let first = *map.get(&first_slot).unwrap();
    let second = *map.get(&second_slot).unwrap();
    drop(map);
    let mut absorb = NamingBatch::new();
    absorb.merge(
        &[NameInput::Existing(first), NameInput::Existing(second)],
        MergePosture::KeepParent(NameInput::Existing(first)),
        target.id(),
    );
    w.rename::<Note>(&absorb)?;
    Ok(())
}

#[worth_query_host::action(name = "catalog.split_sections", writes(Section), with = CatalogHooks)]
pub fn split_sections(
    w: &mut Draft<'_, Catalog, SplitSections>,
    hooks: &CatalogHooks,
    parent_slot: u32,
    first_section: EntityRef<Section>,
    second_section: EntityRef<Section>,
) -> Result<(), Error> {
    let parent = *hooks.names.lock().unwrap().get(&parent_slot).unwrap();
    let parts = [
        (Ordinal { index: 1 }, first_section),
        (Ordinal { index: 2 }, second_section),
    ];
    w.split_entity::<Sections, _>(parent, Role::Part, &parts)
        .map(drop)
}

#[worth_query_host::action(name = "catalog.name_note", writes(Note))]
pub fn name_note(
    w: &mut Draft<'_, Catalog, NameNote>,
    note: EntityRef<Note>,
    label: BoundedString<32>,
) -> Result<(), Error> {
    w.name_entity(note, "catalog.notes", label.as_str().as_bytes())
        .map(drop)
}

#[worth_query_host::action(name = "catalog.insert_finish_and_look", writes(Finish, Look))]
pub fn insert_finish_and_look(
    w: &mut Draft<'_, Catalog, InsertFinishAndLook>,
    item: EntityRef<Item>,
) -> Result<(EntityRef<Finish>, EntityRef<Look>), Error> {
    let finish = w.insert_owned(item, Finish { slot: 1 })?;
    Ok((finish, w.insert_owned(finish, Look { slot: 1, gloss: 10 })?))
}

#[worth_query_host::action(name = "catalog.set_look_gloss", writes(Look))]
pub fn set_look_gloss(
    w: &mut Draft<'_, Catalog, SetLookGloss>,
    look: EntityRef<Look>,
    gloss: u16,
) -> Result<(), Error> {
    w.set(look, Look::GLOSS, gloss)
}

#[worth_query_host::action(name = "catalog.reparent_finish", writes(Finish))]
pub fn reparent_finish(
    w: &mut Draft<'_, Catalog, ReparentFinish>,
    finish: EntityRef<Finish>,
    new_item: EntityRef<Item>,
) -> Result<(), Error> {
    w.reparent(finish, new_item)
}

#[worth_query_host::action(name = "catalog.insert_finish", writes(Finish))]
pub fn insert_finish(
    w: &mut Draft<'_, Catalog, InsertFinish>,
    item: EntityRef<Item>,
    slot: u16,
) -> Result<EntityRef<Finish>, Error> {
    w.insert_owned(item, Finish { slot })
}

#[worth_query_host::action(ephemeral, name = "catalog.relate_rating", writes(Rating))]
pub fn relate_rating(
    w: &mut Draft<'_, Catalog, RelateRating>,
    item: EntityRef<Item>,
    analysis: EntityRef<Analysis>,
    score: u32,
) -> Result<worth_query_decl::lowering::RelationId<Rating>, Error> {
    w.relate_identified(item, analysis, Rating { score })
}

#[worth_query_host::action(name = "catalog.set_item_revision", writes(Item))]
pub fn set_item_revision(
    w: &mut Draft<'_, Catalog, SetItemRevision>,
    item: EntityRef<Item>,
    revision: u32,
) -> Result<(), Error> {
    w.set(item, Item::REVISION, revision)
}

#[worth_query_host::action(name = "catalog.insert_note", writes(Note))]
pub fn insert_note(
    w: &mut Draft<'_, Catalog, InsertNote>,
    section: EntityRef<Section>,
    number: u32,
) -> Result<EntityRef<Note>, Error> {
    w.insert(Note { section, number })
}

#[worth_query_host::action(name = "catalog.delete_section", writes(Section))]
pub fn delete_section(
    w: &mut Draft<'_, Catalog, DeleteSection>,
    section: EntityRef<Section>,
) -> Result<(), Error> {
    w.delete(section)
}

#[worth_query_host::action(name = "catalog.delete_item", writes(Item))]
pub fn delete_item(
    w: &mut Draft<'_, Catalog, DeleteItem>,
    item: EntityRef<Item>,
) -> Result<(), Error> {
    w.delete(item)
}

#[derive(Clone, Copy, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "catalog.rating_handle")]
pub struct RatingHandle(pub worth_query_decl::EntityId);

#[worth_query_host::action(name = "catalog.set_rating_score", writes(Rating))]
pub fn set_rating_score(
    w: &mut Draft<'_, Catalog, SetRatingScore>,
    rating: RatingHandle,
    score: u32,
) -> Result<(), Error> {
    let rating = worth_query_decl::lowering::RelationId::<Rating>::new(rating.0).unwrap();
    w.set_payload(rating, Rating::SCORE, score)
}

#[worth_query_host::action(name = "catalog.rewire_rating", writes(Rating))]
pub fn rewire_rating(
    w: &mut Draft<'_, Catalog, RewireRating>,
    rating: RatingHandle,
    item: EntityRef<Item>,
    analysis: EntityRef<Analysis>,
) -> Result<(), Error> {
    let rating = worth_query_decl::lowering::RelationId::<Rating>::new(rating.0).unwrap();
    w.rewire(rating, item, analysis)
}

#[worth_query_host::action(name = "catalog.edit_draft_add_analysis", writes(Note, Analysis, Uses))]
pub fn edit_draft_add_analysis(
    w: &mut Draft<'_, Catalog, EditDraftAddAnalysis>,
    draft_note: EntityRef<Note>,
    note_number: u32,
    released_item: EntityRef<Item>,
    score: u32,
) -> Result<EntityRef<Analysis>, Error> {
    w.set(draft_note, Note::NUMBER, note_number)?;
    let analysis = w.insert(Analysis {
        item: released_item,
        score,
    })?;
    w.relate::<Uses>(analysis, released_item)?;
    Ok(analysis)
}

worth_program! {
    pub struct Catalog;
    name: "catalog",



    resources: [CatalogHooks],
    declare: [
        Item, Section, Note, Analysis, Finish, Look,
        CreateRows, SetState, EditAndRelease, ThawAndEdit, SetNoteNumber,
        RelateCites, SetAnalysisScore, SetupNames, NameTwoNotes, PreserveName,
        AbsorbNames, SplitSections, NameNote, InsertFinishAndLook, SetLookGloss,
        ReparentFinish, InsertFinish, RelateRating, SetItemRevision, InsertNote,
        DeleteSection, DeleteItem, SetRatingScore, RewireRating, EditDraftAddAnalysis,
        Sections, Notes, Cites, Uses, Rating
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn act<A>(s: &Session<Catalog>, input: A) -> Result<A::Made, Error>
where
    Catalog: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Catalog, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    s.act(input).map_err(worth_query_host::Error::from)
}

pub(super) fn open(disk: &RamDisk) -> Home<Catalog> {
    open_with_hooks(disk, CatalogHooks::default())
}

fn open_with_hooks(disk: &RamDisk, hooks: CatalogHooks) -> Home<Catalog> {
    worth_query_open::HomeBuilder::<Catalog>::new(RamMedia::new(disk), config())
        .provide(hooks)
        .open()
        .unwrap()
        .0
}

pub struct Rows {
    item: EntityRef<Item>,
    section: EntityRef<Section>,
    pub(super) note: EntityRef<Note>,
    analysis: EntityRef<Analysis>,
}

fn create(s: &Session<Catalog>) -> Result<Rows, Error> {
    s.act_ephemeral(CreateRows {})
}

fn state(s: &Session<Catalog>, item: EntityRef<Item>, value: ItemState) {
    act(s, SetState { item, value }).unwrap();
}

fn frozen<T>(result: Result<T, Error>, id: EntityId) {
    match result.map_err(worth_query_runtime::error_into_inner) {
        Err(worth_query_runtime::ErrorInner::Frozen { owner }) => assert_eq!(owner, id),
        Err(e) => panic!("expected frozen owner, got {e:?}"),
        Ok(_) => panic!("edited a frozen class"),
    }
}

#[test]
fn hidden_thaw_cannot_edit_or_refreeze_in_one_commit() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = create(&s).unwrap();
    frozen(
        act(
            &s,
            EditAndRelease {
                item: a.item,
                note: a.note,
                number: 9,
            },
        ),
        a.item.id(),
    );
    state(&s, a.item, ItemState::Released);
    for refreeze in [false, true] {
        frozen(
            act(
                &s,
                ThawAndEdit {
                    item: a.item,
                    note: a.note,
                    number: 9,
                    refreeze,
                },
            ),
            a.item.id(),
        );
    }
    assert_eq!(
        s.pin().unwrap().row(a.item).unwrap().state,
        ItemState::Released
    );
    assert_eq!(s.pin().unwrap().row(a.note).unwrap().number, 1);
}

#[test]
fn a_racing_release_forces_the_child_edit_to_retry_on_the_frozen_head() {
    let hooks = CatalogHooks::default();
    let home = open_with_hooks(&RamDisk::new(), hooks.clone());
    let who = principal(&home, "editor", OWNER);
    let editor = home.session(who).unwrap();
    let rows = create(&editor).unwrap();
    *hooks.release_on_first.lock().unwrap() = Some((home.clone(), who, rows.item));
    let outcome = act(
        &editor,
        SetNoteNumber {
            note: rows.note,
            number: 9,
            race: true,
        },
    );
    frozen(outcome, rows.item.id());
    assert_eq!(hooks.attempts.load(Ordering::SeqCst), 2);
    let pin = editor.pin().unwrap();
    assert_eq!(pin.row(rows.note).unwrap().number, 1);
    assert_eq!(pin.row(rows.item).unwrap().state, ItemState::Released);
}

// Each scenario produces exactly one effective member change. A forward
// starts at the frozen head and crosses two lawful source commits.
fn movement(path: &str, outgoing: bool, released: bool) -> bool {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = create(&s).unwrap();
    let change = || {
        if outgoing {
            act(
                &s,
                RelateCites {
                    note: a.note,
                    analysis: a.analysis,
                },
            )
        } else {
            act(
                &s,
                SetNoteNumber {
                    note: a.note,
                    number: 2,
                    race: false,
                },
            )
        }
    };
    let head = || s.pin().unwrap().commit();
    let branches = s.branches();
    if path == ".revert" {
        change().unwrap();
    }
    let selected = head();
    if released && path == ".forward" {
        state(&s, a.item, ItemState::Released);
    }
    let feature = branches.create("feature").unwrap();
    if matches!(path, ".forward" | ".merge" | ".pick") {
        branches.switch(feature).unwrap();
        if released && path == ".forward" {
            state(&s, a.item, ItemState::Draft);
        }
        change().unwrap();
    }
    let picked = head();
    branches.switch(MAIN).unwrap();
    if path != ".forward" && released {
        state(&s, a.item, ItemState::Released);
    }
    if path == ".merge" && !released {
        act(
            &s,
            SetAnalysisScore {
                analysis: a.analysis,
                score: 7,
            },
        )
        .unwrap();
    }
    let before = head();
    if matches!(path, ".forward" | ".merge") {
        let preview = branches.review(worth_query_host::ReviewTarget::Merge(feature));
        if released {
            frozen(preview, a.item.id());
        } else {
            assert_eq!(preview.unwrap().fast_forward(), path == ".forward");
        }
        assert_eq!(head(), before);
    }
    let result = match path {
        ".action" => change(),
        ".forward" | ".merge" => branches.merge_branch(feature, None, None).map(drop),
        ".pick" => branches.cherry_pick(picked).map(drop),
        ".revert" => branches.revert_commit(selected).map(drop),
        _ => panic!("unknown write kind {path}"),
    };
    if result.is_err() {
        frozen(result, a.item.id());
        assert_eq!(head(), before);
        return false;
    }
    assert_ne!(head(), before);
    if path == ".forward" {
        assert_eq!(head(), picked);
    }
    if path == ".merge" {
        assert_ne!(head(), picked);
    }
    let pin = s.pin().unwrap();
    let applied = if outgoing {
        pin.edge::<Cites>(a.note, a.analysis).unwrap()
    } else {
        pin.row(a.note).unwrap().number == 2
    };
    assert_eq!(applied, path != ".revert");
    true
}

#[test]
fn every_write_kind_matches_the_frozen_class_vector() {
    let lean = include_str!("../../../../proofs/lean/composition/durable_answers/FrozenClass.lean");
    let mut actual = Vec::new();
    for path in items(definition(lean, "writeKinds")) {
        for outgoing in [false, true] {
            for released in [true, false] {
                actual.push(movement(path, outgoing, released));
            }
        }
    }
    assert_eq!(actual.len(), 20);
    assert_eq!(format!("{actual:?}"), vector(lean, "write_vector"));
}

mod bank;
mod recovery;

mod declared_names;
mod projection;

mod frozen_ownership;
