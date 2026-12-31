//! The same release action guards future class additions, including
//! nested children, relation payloads and movements without a new commit.

use super::fixture::{config, principal, OWNER};
use super::lean_vectors::{definition, items, vector};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, ProgramDecl, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthEntity, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{
    Acted, Draft, Error, Home, MergePosture, NameInput, NamingBatch, RamDisk, RamMedia, Run,
    Session, MAIN,
};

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

#[derive(WorthAction)]
#[worth(
    name = "catalog.edit",
    writes(Item, Section, Note, Analysis, Uses, Cites, Rating, Finish, Look)
)]
pub struct Edit {}

worth_program! {
    pub struct Catalog;
    name: "catalog",
    entities: [Item, Section, Note, Analysis, Finish, Look],
    naming: [Sections, Notes],
    relations: [Cites, Uses, Rating],
    actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Writer<'a> = Draft<'a, Catalog, Edit>;

fn edit<R>(
    s: &Session<Catalog>,
    write: impl FnMut(&mut Writer<'_>) -> Result<R, Error>,
) -> Result<R, Error> {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, write)
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

fn open(disk: &RamDisk) -> Home<Catalog> {
    Home::<Catalog>::open(RamMedia::new(disk), config())
        .unwrap()
        .0
}

struct Rows {
    item: EntityRef<Item>,
    section: EntityRef<Section>,
    note: EntityRef<Note>,
    analysis: EntityRef<Analysis>,
}

fn create(w: &mut Writer<'_>) -> Result<Rows, Error> {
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

fn state(s: &Session<Catalog>, rows: &Rows, value: ItemState) {
    edit(s, |w| w.set(rows.item, Item::STATE, value)).unwrap();
}

fn frozen<T>(result: Result<T, Error>, id: EntityId) {
    match result {
        Err(Error::Frozen { owner }) => assert_eq!(owner, id),
        Err(e) => panic!("expected frozen owner, got {e:?}"),
        Ok(_) => panic!("edited a frozen class"),
    }
}

#[test]
fn persistent_names_cannot_change_while_a_class_is_frozen() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let c = edit(&s, create).unwrap();
    let (named, parent, unnamed) = edit(&s, |w| {
        let named = w.name_entity(a.note, "catalog.notes", b"first")?.0;
        let parent = w.name_entity(a.section, "catalog.sections", b"parent")?.0;
        let unnamed = w.insert(Note {
            section: a.section,
            number: 2,
        })?;
        Ok((named, parent, unnamed))
    })
    .unwrap();
    let mut batch = NamingBatch::new();
    batch.preserve(NameInput::Existing(named), b.note.id());
    let parts = [
        (Ordinal { index: 1 }, b.section),
        (Ordinal { index: 2 }, c.section),
    ];
    state(&s, &a, ItemState::Released);
    let before = s.pin().unwrap().commit();
    frozen(edit(&s, |w| w.rename(&batch)), a.item.id());
    frozen(
        edit(&s, |w| {
            w.split_entity::<Sections, _>(parent, Role::Part, &parts)
        }),
        a.item.id(),
    );
    frozen(
        edit(&s, |w| w.name_entity(unnamed, "catalog.notes", b"second")),
        a.item.id(),
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    state(&s, &a, ItemState::Draft);
    edit(&s, |w| w.rename(&batch)).unwrap();
    assert_eq!(s.pin().unwrap().name_of(b.note.id()).unwrap(), Some(named));
    edit(&s, |w| {
        w.split_entity::<Sections, _>(parent, Role::Part, &parts)
    })
    .unwrap();
    edit(&s, |w| w.name_entity(unnamed, "catalog.notes", b"second")).unwrap();
}

#[test]
fn declared_names_stay_on_their_table_and_keep_their_identity_across_branch_absorption() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let (first, second) = edit(&s, |w| {
        Ok((
            w.name_entity(a.note, "catalog.notes", b"first")?.0,
            w.name_entity(b.note, "catalog.notes", b"second")?.0,
        ))
    })
    .unwrap();
    let pick = s.pin().unwrap().named::<Notes>(a.note).unwrap();
    let mut wrong = NamingBatch::new();
    wrong.preserve(NameInput::Existing(first), a.section.id());
    let refusal = edit(&s, |w| w.rename(&wrong)).unwrap_err();
    assert!(matches!(refusal, Error::Relational(inner)
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == first.id())));

    let branches = s.branches();
    let feature = branches.create("absorb").unwrap();
    branches.switch(feature).unwrap();
    let mut absorb = NamingBatch::new();
    absorb.merge(
        &[NameInput::Existing(first), NameInput::Existing(second)],
        MergePosture::KeepParent(NameInput::Existing(first)),
        a.note.id(),
    );
    edit(&s, |w| w.rename(&absorb)).unwrap();
    branches.switch(MAIN).unwrap();
    edit(&s, |w| w.set(a.item, Item::REVISION, 2)).unwrap();
    branches.merge_branch(feature, None, None).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.named::<Notes>(a.note).unwrap(), pick);
    assert_eq!(pin.name_of(b.note.id()).unwrap(), None);

    // Absorption consumes the occurrence even without typed split roles.
    let reuse = edit(&s, |w| w.name_entity(b.note, "catalog.notes", b"second")).unwrap_err();
    assert!(matches!(reuse, Error::Relational(inner)
        if matches!(*inner, worth_relational::Error::Naming("a split or merge consumed this name"))));
    assert_eq!(s.pin().unwrap().commit(), pin.commit());
    assert_eq!(s.pin().unwrap().name_of(b.note.id()).unwrap(), None);
}

// Each scenario produces exactly one effective member change. A forward
// starts at the frozen head and crosses two lawful source commits.
fn movement(path: &str, outgoing: bool, released: bool) -> bool {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let change = || {
        edit(&s, |w| {
            if outgoing {
                w.relate::<Cites>(a.note, a.analysis)
            } else {
                w.set(a.note, Note::NUMBER, 2)
            }
        })
    };
    let head = || s.pin().unwrap().commit();
    let branches = s.branches();
    if path == ".revert" {
        change().unwrap();
    }
    let selected = head();
    if released && path == ".forward" {
        state(&s, &a, ItemState::Released);
    }
    let feature = branches.create("feature").unwrap();
    if matches!(path, ".forward" | ".merge" | ".pick") {
        branches.switch(feature).unwrap();
        if released && path == ".forward" {
            state(&s, &a, ItemState::Draft);
        }
        change().unwrap();
    }
    let picked = head();
    branches.switch(MAIN).unwrap();
    if path != ".forward" && released {
        state(&s, &a, ItemState::Released);
    }
    if path == ".merge" && !released {
        edit(&s, |w| w.set(a.analysis, Analysis::SCORE, 7)).unwrap();
    }
    let before = head();
    if matches!(path, ".forward" | ".merge") {
        let preview = branches.review(feature);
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

mod bank;

mod recovery;

mod projection;

mod frozen_edits;
