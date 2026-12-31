//! The same release action guards future class additions, including
//! nested children, relation payloads and movements without a new commit.

use super::fixture::{config, principal, OWNER};
use super::lean_vectors::{definition, items, vector};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, ProgramDecl, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthEntity, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{MergePosture, RamDisk, RamMedia};
use worth_query_ops::{NameInput, NamingBatch};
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
    mut write: impl FnMut(&mut Writer<'_>) -> Result<R, Error>,
) -> Result<R, Error> {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| write(draft))
        .and_then(Acted::executed)
        .map(|(value, _)| value)
}

fn open(disk: &RamDisk) -> Home<Catalog> {
    worth_query_open::HomeBuilder::<Catalog>::new(RamMedia::new(disk), config())
        .open()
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
    let a = edit(&s, create).unwrap();
    frozen(
        edit(&s, |w| {
            w.set(a.note, Note::NUMBER, 9)?;
            w.set(a.item, Item::STATE, ItemState::Released)
        }),
        a.item.id(),
    );
    state(&s, &a, ItemState::Released);
    for refreeze in [false, true] {
        frozen(
            edit(&s, |w| {
                w.set(a.item, Item::STATE, ItemState::Draft)?;
                w.set(a.note, Note::NUMBER, 9)?;
                if refreeze {
                    w.set(a.item, Item::STATE, ItemState::Released)?;
                }
                Ok(())
            }),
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
    let home = open(&RamDisk::new());
    let who = principal(&home, "editor", OWNER);
    let editor = home.session(who).unwrap();
    let releaser = home.session(who).unwrap();
    let rows = edit(&editor, create).unwrap();
    let mut attempts = 0;
    let outcome = edit(&editor, |w| {
        attempts += 1;
        if attempts == 1 {
            state(&releaser, &rows, ItemState::Released);
        }
        w.set(rows.note, Note::NUMBER, 9)
    });
    frozen(outcome, rows.item.id());
    assert_eq!(attempts, 2);
    let pin = editor.pin().unwrap();
    assert_eq!(pin.row(rows.note).unwrap().number, 1);
    assert_eq!(pin.row(rows.item).unwrap().state, ItemState::Released);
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
