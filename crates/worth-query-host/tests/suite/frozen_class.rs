//! The same release action guards future class additions, including
//! nested children, relation payloads and movements without a new commit.

use super::fixture::{config, principal, OWNER};
use super::lean_vectors::{definition, items, vector};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProgramDecl, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthSchema,
};
use worth_query_host::{
    Acted, Draft, EntityId, Error, Home, MergePosture, NameInput, NamingBatch, RamDisk, RamMedia,
    Run, Session, MAIN,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(namespace = "catalog.state")]
#[repr(u8)]
pub enum ItemState {
    Draft = 1,
    Released = 2,
}

#[derive(WorthSchema)]
#[worth(entity = "catalog.item", frozen_when(STATE = ItemState::Released))]
pub struct Item {
    pub state: ItemState,
    pub revision: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "catalog.section", disclosed_with = Item)]
pub struct Section {
    pub item: EntityRef<Item>,
}

#[derive(WorthSchema)]
#[worth(entity = "catalog.note", disclosed_with = Section)]
pub struct Note {
    pub section: EntityRef<Section>,
    pub number: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "catalog.analysis")]
pub struct Analysis {
    #[worth(weak_ref = "item analysed at submission")]
    pub item: EntityRef<Item>,
    pub score: u32,
}

#[derive(WorthSchema)]
#[worth(relation = "catalog.cites", from = Note, to = Analysis)]
pub struct Cites;

#[derive(WorthSchema)]
#[worth(relation = "catalog.uses", from = Analysis, to = Item)]
pub struct Uses;

#[derive(WorthSchema)]
#[worth(relation = "catalog.rating", from = Item, to = Analysis, identifiable)]
pub struct Rating {
    pub score: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "catalog.roles")]
#[repr(u16)]
pub enum Role {
    Part = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "catalog.ordinal", role = Role)]
pub struct Ordinal {
    index: u32,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "catalog.sections", entity = Section, role = Role, split(Part = Ordinal))]
pub struct Sections;

#[derive(WorthNamingScheme)]
#[worth(scheme = "catalog.notes", entity = Note, role = Role)]
pub struct Notes;

#[derive(WorthSchema)]
#[worth(entity = "catalog.finish", owned_by = Item, key = slot)]
pub struct Finish {
    pub slot: u16,
}

#[derive(WorthSchema)]
#[worth(entity = "catalog.look", owned_by = Finish, key = slot)]
pub struct Look {
    pub slot: u16,
    pub gloss: u16,
}

#[derive(WorthAction)]
#[worth(
    action = "catalog.edit",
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

#[test]
fn a_name_only_change_is_checked_in_previews_and_at_landing() {
    for forward in [true, false] {
        let home = open(&RamDisk::new());
        let s = home.session(principal(&home, "editor", OWNER)).unwrap();
        let rows = edit(&s, create).unwrap();
        let branches = s.branches();
        if forward {
            state(&s, &rows, ItemState::Released);
        }
        let feature = branches.create("name").unwrap();
        branches.switch(feature).unwrap();
        if forward {
            state(&s, &rows, ItemState::Draft);
        }
        edit(&s, |w| w.name_entity(rows.note, "catalog.notes", b"new")).unwrap();
        branches.switch(MAIN).unwrap();
        if !forward {
            state(&s, &rows, ItemState::Released);
        }
        let before = s.pin().unwrap().commit();
        frozen(branches.review(feature), rows.item.id());
        frozen(branches.merge_branch(feature, None, None), rows.item.id());
        assert_eq!(s.pin().unwrap().commit(), before);
        assert_eq!(s.pin().unwrap().name_of(rows.note.id()).unwrap(), None);
    }
}

#[test]
fn owned_finishes_and_their_looks_follow_the_item_state() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let (finish, look) = edit(&s, |w| {
        let finish = w.insert_owned(a.item, Finish { slot: 1 })?;
        Ok((finish, w.insert_owned(finish, Look { slot: 1, gloss: 10 })?))
    })
    .unwrap();
    state(&s, &a, ItemState::Released);
    let before = s.pin().unwrap().commit();
    frozen(edit(&s, |w| w.set(look, Look::GLOSS, 20)), a.item.id());
    frozen(edit(&s, |w| w.reparent(finish, b.item)), a.item.id());
    frozen(
        edit(&s, |w| w.insert_owned(a.item, Finish { slot: 2 })),
        a.item.id(),
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    state(&s, &a, ItemState::Draft);
    edit(&s, |w| w.set(look, Look::GLOSS, 20)).unwrap();
    assert_eq!(s.pin().unwrap().row(look).unwrap().gloss, 20);
}

#[test]
fn released_item_beside_drafts() {
    let program = ProgramDecl::of::<Catalog>().unwrap();
    assert_eq!(program.frozen_members::<Item>().unwrap(),
        "Frozen tables: catalog.finish, catalog.item, catalog.look, catalog.note, catalog.section\nFrozen outgoing relations: catalog.cites, catalog.rating\nWritable incoming relations (where used): catalog.uses");
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let rating = edit(&s, |w| {
        w.relate_identified(a.item, a.analysis, Rating { score: 1 })
    })
    .unwrap();
    state(&s, &a, ItemState::Released);
    drop(s);
    home.close().unwrap();
    drop(home);
    let reopened = open(&disk);
    let s = reopened.session(who).unwrap();
    let owner = a.item.id();
    let before = s.pin().unwrap();
    frozen(edit(&s, |w| w.set(a.item, Item::REVISION, 2)), owner);
    frozen(
        edit(&s, |w| {
            w.insert(Note {
                section: a.section,
                number: 2,
            })
        }),
        owner,
    );
    frozen(edit(&s, |w| w.delete(a.section)), owner);
    frozen(edit(&s, |w| w.delete(a.item)), owner);
    frozen(edit(&s, |w| w.set_payload(rating, Rating::SCORE, 2)), owner);
    frozen(edit(&s, |w| w.rewire(rating, b.item, a.analysis)), owner);
    assert_eq!(s.pin().unwrap().commit(), before.commit());
    let analysis = edit(&s, |w| {
        w.set(b.note, Note::NUMBER, 3)?;
        let analysis = w.insert(Analysis {
            item: a.item,
            score: 8,
        })?;
        w.relate::<Uses>(analysis, a.item)?;
        Ok(analysis)
    })
    .unwrap();
    {
        let pin = s.pin().unwrap();
        assert!(pin.edge::<Uses>(analysis, a.item).unwrap());
        assert_eq!(pin.row(b.note).unwrap().number, 3);
    }
    state(&s, &a, ItemState::Draft);
    edit(&s, |w| w.set(a.note, Note::NUMBER, 4)).unwrap();
    assert_eq!(before.row(a.note).unwrap().number, 1);
    assert_eq!(s.pin().unwrap().row(a.note).unwrap().number, 4);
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

mod bank {
    use super::*;
    use worth_query_decl::WorthProducer;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, WorthBinaryValue)]
    #[worth(namespace = "bank.state")]
    #[repr(u8)]
    pub enum State {
        Open = 1,
        Closed = 2,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "bank.statement", frozen_when(STATE = State::Closed))]
    pub struct Statement {
        pub state: State,
        pub units: i64,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "bank.line", disclosed_with = Statement)]
    pub struct Line {
        pub statement: EntityRef<Statement>,
        pub amount: i64,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "bank.rate")]
    pub struct Rate {
        #[worth(public_projection)]
        pub price: i64,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "bank.quote", from = Statement, to = Rate, max_out = 1)]
    pub struct Quote;

    #[derive(WorthProducer)]
    #[worth(producer = "bank.convert", evaluation = fresh, output = i64, required,
        reads(Statement), linked(Quote, Rate::PRICE))]
    pub struct Converted;

    #[derive(WorthAction)]
    #[worth(action = "bank.post", writes(Statement, Line, Rate, Quote))]
    pub struct Post {}

    worth_program! {
        pub struct Bank;
        name: "bank",
        entities: [Statement, Line, Rate],
        relations: [Quote],
        actions: [Post],
        producers: [Converted],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    #[test]
    fn closed_statement_preserves_lines_and_recomputes_at_the_current_rate() {
        let home = Home::<Bank>::builder(RamMedia::new(&RamDisk::new()), config())
            .produce::<Converted, Statement>(|reads, id| {
                let price = reads
                    .linked_field::<Quote, _, _>(id, Rate::PRICE)?
                    .unwrap_or_default();
                Ok(price * reads.field(id, Statement::UNITS)?)
            })
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "teller", OWNER);
        let s = home.session(who).unwrap();
        let ((statement, line, rate), _) = s
            .act::<Post, _>(Run::Fresh, who, None, |w| {
                let statement = w.insert(Statement {
                    state: State::Open,
                    units: 3,
                })?;
                let line = w.insert(Line {
                    statement,
                    amount: 3,
                })?;
                let rate = w.insert(Rate { price: 2 })?;
                w.relate::<Quote>(statement, rate)?;
                Ok((statement, line, rate))
            })
            .and_then(Acted::executed)
            .unwrap();
        s.act::<Post, _>(Run::Fresh, who, None, |w| {
            w.set(statement, Statement::STATE, State::Closed)
        })
        .unwrap();
        let closed = s.pin().unwrap();
        frozen(
            s.act::<Post, _>(Run::Fresh, who, None, |w| w.set(line, Line::AMOUNT, 7)),
            statement.id(),
        );
        s.act::<Post, _>(Run::Fresh, who, None, |w| w.set(rate, Rate::PRICE, 5))
            .unwrap();
        assert_eq!(closed.produced::<Converted, _>(statement).unwrap(), Some(6));
        let latest = s.pin().unwrap();
        assert_eq!(
            latest.produced::<Converted, _>(statement).unwrap(),
            Some(15)
        );
        assert_eq!(latest.row(line).unwrap().amount, 3);
    }
}

mod recovery {
    use super::*;

    // All persisted coordinates match. Only the variant differs.
    #[derive(WorthSchema)]
    #[worth(entity = "catalog.item", frozen_when(STATE = ItemState::Draft))]
    pub struct Changed {
        pub state: ItemState,
        pub revision: u32,
    }

    worth_program! {
        pub struct Original;
        name: "catalog",
        entities: [Item],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    worth_program! {
        pub struct Revised;
        name: "catalog",
        entities: [Changed],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    #[test]
    fn reopening_cannot_change_only_the_frozen_variant() {
        let disk = RamDisk::new();
        let home = Home::<Original>::open(RamMedia::new(&disk), config())
            .unwrap()
            .0;
        principal(&home, "editor", OWNER);
        home.checkpoint().unwrap();
        home.close().unwrap();
        drop(home);
        let result = Home::<Revised>::open(RamMedia::new(&disk), config());
        assert!(matches!(result, Err(Error::Relational(inner))
            if matches!(*inner, worth_relational::Error::Schema("incompatible index or derived declarations"))));
    }
}

mod projection {
    use super::*;
    use crate::suite::fixture::Ordinal;
    use worth_query_decl::WorthProducer;

    #[derive(WorthSchema)]
    #[worth(entity = "catalog.label", disclosed_with = Item, via = item, local_key = Ordinal)]
    pub struct Label {
        pub item: EntityRef<Item>,
        pub text: u32,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "catalog.shows", from = Item, to = Label)]
    pub struct Shows;

    #[derive(WorthProducer)]
    #[worth(producer = "catalog.render", evaluation = fresh, output = u32, required,
        reads(Item), emits(Label, Shows))]
    pub struct Render;

    worth_program! {
        pub struct Display;
        name: "catalog.display",
        entities: [Item, Label, Section],
        relations: [Shows],
        producers: [Render],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    #[test]
    fn inspection_omits_emitted_tables_and_links() {
        let program = ProgramDecl::of::<Display>().unwrap();
        let report = program.frozen_members::<Item>().unwrap();
        assert!(report.contains("catalog.section"));
        assert!(!report.contains("catalog.label"));
        assert!(!report.contains("catalog.shows"));
    }
}
