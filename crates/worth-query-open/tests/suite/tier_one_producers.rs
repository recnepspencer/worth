//! Tier-one producers settle inside the commit that changes what they
//! read: a required output is current in the very commit of its edit, a
//! refusal refuses the whole commit, coupled outputs move together or not
//! at all, a home missing a required implementation never opens, and a
//! produced output is disclosed like the fields it reads.

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef,
    Error as DeclError, ProducerRefusal, ProgramDecl, RebacPolicy, SecretField, WorthBinaryValue,
    WorthEntity, WorthProducer,
};
use worth_query_host::{
    Acted, Draft, Error, Grant, GrantTarget, Home, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{HomeBuilder, ProducerReads, ProducerStop, RamDisk, RamMedia};
use worth_relational::ProducerDefect;

use super::fixture::{config, rights_on, EDITOR, SCOPE, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "sheet.panel")]
pub struct Panel {
    pub width: i64,
    pub height: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A panel's area, settled with its perimeter.
#[derive(WorthProducer)]
#[worth(name = "sheet.area", subject = Panel, output = i64, reads(Panel::{WIDTH, HEIGHT}))]
pub struct Area;

/// A panel's area, shown as the cost of another panel.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown_on, name = "sheet.measured")]
pub struct Measured {
    panel: EntityRef<Panel>,
    shown_on: EntityRef<Panel>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "sheet.measure", question = Measured, publishes = Panel::COST, output = i64, reads(Panel::{COST, HEIGHT, WIDTH}))]
pub struct Measure;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "sheet.unbounded")]
pub enum Unbounded {
    #[worth(say = "a negative perimeter")]
    NegativePerimeter,
}

/// A panel's perimeter; a negative one refuses its commit.
#[derive(WorthProducer)]
#[worth(name = "sheet.perimeter", refusal = Unbounded, subject = Panel, output = i64, reads(Panel::{WIDTH, HEIGHT}))]
pub struct Perimeter;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "sheet.unpriced")]
pub enum Unpriced {
    #[worth(say = "an empty panel has no unit price")]
    EmptyPanel,
}

/// A panel's cost per unit of area; an empty panel refuses its commit.
#[derive(WorthProducer)]
#[worth(name = "sheet.unit_price", refusal = Unpriced, subject = Panel, output = i64, reads(Panel::{COST, HEIGHT, WIDTH}))]
pub struct UnitPrice;

#[worth_query_host::action(name = "sheet.insert_panel", writes(Panel))]
pub fn insert_panel(
    d: &mut Draft<'_, Sheet, InsertPanel>,
    width: i64,
    height: i64,
    cost: i64,
) -> Result<EntityRef<Panel>, Error> {
    d.insert(Panel {
        width,
        height,
        cost,
    })
}

#[worth_query_host::action(name = "sheet.set_width", writes(Panel::WIDTH))]
pub fn set_width(
    d: &mut Draft<'_, Sheet, SetWidth>,
    panel: EntityRef<Panel>,
    width: i64,
) -> Result<(), Error> {
    d.set(panel, Panel::WIDTH, width)
}

#[worth_query_host::action(name = "sheet.set_size", writes(Panel::WIDTH, Panel::HEIGHT))]
pub fn set_size(
    d: &mut Draft<'_, Sheet, SetSize>,
    panel: EntityRef<Panel>,
    width: i64,
    height: i64,
) -> Result<(), Error> {
    d.set(panel, Panel::WIDTH, width)?;
    d.set(panel, Panel::HEIGHT, height)
}

#[worth_query_host::action(name = "sheet.zero_and_insert", writes(Panel))]
pub fn zero_and_insert(
    d: &mut Draft<'_, Sheet, ZeroAndInsert>,
    panel: EntityRef<Panel>,
) -> Result<EntityRef<Panel>, Error> {
    d.set(panel, Panel::WIDTH, 0)?;
    d.insert(Panel {
        width: 1,
        height: 1,
        cost: 1,
    })
}

#[worth_query_host::action(name = "sheet.delete_panel", writes(Panel))]
pub fn delete_panel(
    d: &mut Draft<'_, Sheet, DeletePanel>,
    panel: EntityRef<Panel>,
) -> Result<(), Error> {
    d.delete(panel)
}

worth_program! {
    pub struct Sheet;
    name: "sheet.core",
    version: 1,


    declare: [Panel, Area, Perimeter, UnitPrice, InsertPanel, SetWidth, SetSize, ZeroAndInsert, DeletePanel, Measure],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A rate card, which may sit in a scope a panel's viewer cannot read.
#[derive(WorthEntity)]
#[worth(name = "sheet.rate_card")]
pub struct RateCard {
    pub rate: i64,
}

/// A panel's price from a rate card: it reads another entity's rows, whose
/// scope its output, disclosed with the panel, would not carry.
#[derive(WorthProducer)]
#[worth(name = "sheet.list_price", subject = Panel, output = i64, reads(Panel::WIDTH, RateCard::RATE))]
pub struct ListPrice;

worth_program! {
    pub struct Priced;
    name: "sheet.priced",
    version: 1,


    declare: [Panel, RateCard, ListPrice],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A locker whose code is secret.
#[derive(WorthEntity)]
#[worth(name = "sheet.locker")]
pub struct Locker {
    pub size: i64,
    pub code: Option<SecretField<BoundedString<16>>>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Locker::CODE))]
pub struct LockerCode;

/// Whether a locker is locked: it reads the secret code.
#[derive(WorthProducer)]
#[worth(name = "sheet.locked", subject = Locker, output = i64, includes(LockerCode))]
pub struct Locked;

worth_program! {
    pub struct Lockers;
    name: "sheet.lockers",
    version: 1,


    declare: [Locker, Locked],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A panel's width and height: two tracked field reads, so an edit of its
/// cost alone never re-evaluates what reads only these.
fn extent<
    C: worth_query_decl::lowering::ReadsField<
            Panel,
            <Panel as worth_query_decl::lowering::GroupField<{ Panel::WIDTH.position() }>>::Marker,
        > + worth_query_decl::lowering::ReadsField<
            Panel,
            <Panel as worth_query_decl::lowering::GroupField<{ Panel::HEIGHT.position() }>>::Marker,
        >,
>(
    reads: &mut ProducerReads<'_, C>,
    id: EntityRef<Panel>,
) -> Result<(i64, i64), ProducerStop> {
    Ok((
        reads.read_field(id, Panel::WIDTH)?,
        reads.read_field(id, Panel::HEIGHT)?,
    ))
}

pub(super) fn builder() -> HomeBuilder<Sheet> {
    worth_query_open::HomeBuilder::<Sheet>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_recipe::<Measure>(|r, asked| Ok(r.output::<Area>(asked.panel)?.unwrap()))
        .bind_producer::<Area>(|reads, id| {
            let (width, height) = extent(reads, id)?;
            Ok(width * height)
        })
        .bind_producer::<Perimeter>(|reads, id| {
            let (width, height) = extent(reads, id)?;
            match 2 * (width + height) {
                perimeter if perimeter < 0 => Err(Unbounded::NegativePerimeter.into()),
                perimeter => Ok(perimeter),
            }
        })
}

pub(super) fn complete() -> HomeBuilder<Sheet> {
    builder().bind_producer::<UnitPrice>(|reads, id| {
        let (width, height) = extent(reads, id)?;
        match width * height {
            0 => Err(Unpriced::EmptyPanel.into()),
            area => Ok(reads.read_field(id, Panel::COST)? / area),
        }
    })
}

pub(super) fn principal(home: &Home<Sheet>, name: &str, abilities: &[Ability]) -> Session<Sheet> {
    let who: EntityId = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    for (label, target) in [
        (name.to_owned(), GrantTarget::Scope(SCOPE)),
        (format!("{name}@main"), GrantTarget::Branch(MAIN)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        let grant = Grant::allow(id, who, rights_on(target, abilities), target);
        home.govern(|tx| tx.grant(&grant)).unwrap();
    }
    home.session(who).unwrap()
}

fn sheet() -> (Home<Sheet>, Session<Sheet>) {
    let (home, _) = complete().open().unwrap();
    let editor = principal(&home, "editor", EDITOR);
    (home, editor)
}

fn insert(session: &Session<Sheet>, (width, height): (i64, i64)) -> EntityRef<Panel> {
    session
        .act(Run::fresh(InsertPanel {
            width,
            height,
            cost: 1200,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

#[test]
fn a_required_output_is_current_in_the_very_commit_of_its_edit() {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    let pinned = editor.pin().unwrap();
    assert_eq!(pinned.output::<Area>(id).unwrap(), Some(12));
    assert_eq!(pinned.output::<UnitPrice>(id).unwrap(), Some(100));
    editor
        .act(Run::fresh(SetWidth {
            panel: id,
            width: 6,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let edited = editor.pin().unwrap();
    assert_eq!(edited.output::<Area>(id).unwrap(), Some(24));
    assert_eq!(edited.output::<UnitPrice>(id).unwrap(), Some(50));
    assert_eq!(
        pinned.output::<Area>(id).unwrap(),
        Some(12),
        "the snapshot keeps its commit's output"
    );
}

#[test]
fn a_refusing_required_producer_refuses_its_whole_commit_and_leaves_no_half_state() {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    let before = editor.pin().unwrap().commit();
    let refused = editor
        .act(Run::fresh(ZeroAndInsert { panel: id }))
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(&refused, __e if __e.producer_refusal::<UnitPrice>() == Some(Unpriced::EmptyPanel)),
        "{refused}"
    );
    assert_eq!(refused.spec().code, "HOST_PRODUCER_REFUSED");
    let after = editor.pin().unwrap();
    assert_eq!(
        after.commit(),
        before,
        "nothing of the refused commit published"
    );
    assert_eq!(after.view(id).unwrap().width, 3);
    assert_eq!(after.output::<Area>(id).unwrap(), Some(12));
}

#[test]
fn required_outputs_settle_together_or_not_at_all() {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    editor
        .act(Run::fresh(SetSize {
            panel: id,
            width: 5,
            height: 10,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pinned = editor.pin().unwrap();
    assert_eq!(pinned.output::<Area>(id).unwrap(), Some(50));
    assert_eq!(pinned.output::<Perimeter>(id).unwrap(), Some(30));
    // The perimeter refuses; the area its partner would have settled to
    // (-5 * 2) never publishes either.
    let refused = editor
        .act(Run::fresh(SetSize {
            panel: id,
            width: -5,
            height: 2,
        }))
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(&refused, __e if __e.producer_refusal::<Perimeter>() == Some(Unbounded::NegativePerimeter)),
        "{refused}"
    );
    let after = editor.pin().unwrap();
    assert_eq!(after.commit(), pinned.commit());
    assert_eq!(after.output::<Area>(id).unwrap(), Some(50));
    assert_eq!(after.output::<Perimeter>(id).unwrap(), Some(30));
}

#[test]
fn a_home_missing_a_required_producer_never_opens() {
    let refused = builder().open().err().unwrap();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&refused),
            worth_query_runtime::ErrorInner::ProducerUnregistered {
                producer: "sheet.unit_price"
            }
        ),
        "{refused}"
    );
    assert_eq!(refused.spec().code, "HOST_PRODUCER_UNREGISTERED");
    let refused =
        worth_query_open::HomeBuilder::<Sheet>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .err()
            .unwrap();
    // Nothing answers what the sheet may be asked either.
    assert!(
        matches!(refused, ref e if e.code() == "HOST_RECIPE_BINDING"),
        "{refused}"
    );
}

mod causes;
mod disclosure;
