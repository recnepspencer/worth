//! Tier-one producers settle inside the commit that changes what they
//! read: a required output is current in the very commit of its edit, a
//! refusal refuses the whole commit, coupled outputs move together or not
//! at all, a home missing a required implementation never opens, and a
//! produced output is disclosed like the fields it reads.

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, Disclosed, EntityId, EntityRef,
    Error as DeclError, ProducerRefusal, ProgramDecl, RebacPolicy, SecretField, WorthAction,
    WorthBinaryValue, WorthProducer, WorthQuestion, WorthSchema,
};
use worth_query_host::{
    Acted, Error, Grant, GrantTarget, Home, HomeBuilder, ProducerDefect, ProducerReads,
    ProducerStop, RamDisk, RamMedia, Run, Session, SnapshotRead, MAIN,
};

use super::fixture::{config, rights_on, EDITOR, SCOPE, VIEWER};

#[derive(WorthSchema)]
#[worth(entity = "sheet.panel")]
pub struct Panel {
    pub width: i64,
    pub height: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A panel's area, settled with its perimeter.
#[derive(WorthProducer)]
#[worth(producer = "sheet.area", subject = Panel, output = i64, reads(Panel::{WIDTH, HEIGHT}))]
pub struct Area;

/// A panel's area, shown as the cost of another panel.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "sheet.measured")]
pub struct Measured {
    panel: EntityRef<Panel>,
    shown_on: EntityRef<Panel>,
}

impl WorthQuestion for Measured {
    fn about(&self) -> Option<EntityId> {
        Some(self.shown_on.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "sheet.measure", evaluation = fresh, question = Measured, publishes = Panel::COST, output = i64, reads(Panel::{COST, HEIGHT, WIDTH}))]
pub struct Measure;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "sheet.unbounded")]
pub enum Unbounded {
    #[worth(say = "a negative perimeter")]
    NegativePerimeter,
}

/// A panel's perimeter; a negative one refuses its commit.
#[derive(WorthProducer)]
#[worth(producer = "sheet.perimeter", refusal = Unbounded, subject = Panel, output = i64, reads(Panel::{WIDTH, HEIGHT}))]
pub struct Perimeter;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "sheet.unpriced")]
pub enum Unpriced {
    #[worth(say = "an empty panel has no unit price")]
    EmptyPanel,
}

/// A panel's cost per unit of area; an empty panel refuses its commit.
#[derive(WorthProducer)]
#[worth(producer = "sheet.unit_price", refusal = Unpriced, subject = Panel, output = i64, reads(Panel::{COST, HEIGHT, WIDTH}))]
pub struct UnitPrice;

/// Edits panels.
#[derive(WorthAction)]
#[worth(action = "sheet.edit", writes(Panel))]
pub struct Edit {}

worth_program! {
    pub struct Sheet;
    name: "sheet.core",
    version: 1,
    entities: [Panel],
    actions: [Edit],
    producers: [Area, Perimeter, UnitPrice, Measure],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A rate card, which may sit in a scope a panel's viewer cannot read.
#[derive(WorthSchema)]
#[worth(entity = "sheet.rate_card")]
pub struct RateCard {
    pub rate: i64,
}

/// A panel's price from a rate card: it reads another entity's rows, whose
/// scope its output, disclosed with the panel, would not carry.
#[derive(WorthProducer)]
#[worth(producer = "sheet.list_price", subject = Panel, output = i64, reads(Panel::WIDTH, RateCard::RATE))]
pub struct ListPrice;

worth_program! {
    pub struct Priced;
    name: "sheet.priced",
    version: 1,
    entities: [Panel, RateCard],
    producers: [ListPrice],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A locker whose code is secret.
#[derive(WorthSchema)]
#[worth(entity = "sheet.locker")]
pub struct Locker {
    pub size: i64,
    pub code: Option<SecretField<BoundedString<16>>>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Locker::CODE))]
pub struct LockerCode;

/// Whether a locker is locked: it reads the secret code.
#[derive(WorthProducer)]
#[worth(producer = "sheet.locked", subject = Locker, output = i64, includes(LockerCode))]
pub struct Locked;

worth_program! {
    pub struct Lockers;
    name: "sheet.lockers",
    version: 1,
    entities: [Locker],
    producers: [Locked],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A panel's width and height: two tracked field reads, so an edit of its
/// cost alone never re-evaluates what reads only these.
fn extent<
    C: worth_query_decl::ReadsField<Panel, { Panel::WIDTH.position() }>
        + worth_query_decl::ReadsField<Panel, { Panel::HEIGHT.position() }>,
>(
    reads: &mut ProducerReads<'_, C>,
    id: EntityRef<Panel>,
) -> Result<(i64, i64), ProducerStop> {
    Ok((
        reads.field(id, Panel::WIDTH)?,
        reads.field(id, Panel::HEIGHT)?,
    ))
}

pub(super) fn builder() -> HomeBuilder<Sheet> {
    Home::<Sheet>::builder(RamMedia::new(&RamDisk::new()), config())
        .recipe::<Measure>(|r, asked| Ok(r.produced::<Area, _>(asked.panel)?.unwrap()))
        .produce::<Area>(|reads, id| {
            let (width, height) = extent(reads, id)?;
            Ok(width * height)
        })
        .produce::<Perimeter>(|reads, id| {
            let (width, height) = extent(reads, id)?;
            match 2 * (width + height) {
                perimeter if perimeter < 0 => Err(Unbounded::NegativePerimeter.into()),
                perimeter => Ok(perimeter),
            }
        })
}

pub(super) fn complete() -> HomeBuilder<Sheet> {
    builder().produce::<UnitPrice>(|reads, id| {
        let (width, height) = extent(reads, id)?;
        match width * height {
            0 => Err(Unpriced::EmptyPanel.into()),
            area => Ok(reads.field(id, Panel::COST)? / area),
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
    let row = || Panel {
        width,
        height,
        cost: 1200,
    };
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| w.insert(row()))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

#[test]
fn a_required_output_is_current_in_the_very_commit_of_its_edit() {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    let pinned = editor.pin().unwrap();
    assert_eq!(pinned.produced::<Area>(id).unwrap(), Some(12));
    assert_eq!(pinned.produced::<UnitPrice>(id).unwrap(), Some(100));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Panel::WIDTH, 6)
        })
        .and_then(Acted::executed)
        .unwrap();
    let edited = editor.pin().unwrap();
    assert_eq!(edited.produced::<Area>(id).unwrap(), Some(24));
    assert_eq!(edited.produced::<UnitPrice>(id).unwrap(), Some(50));
    assert_eq!(
        pinned.produced::<Area>(id).unwrap(),
        Some(12),
        "the snapshot keeps its commit's output"
    );
}

/// The error of a commit its unit price refused.
pub fn an_empty_panel_refused() -> Error {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Panel::WIDTH, 0)
        })
        .and_then(Acted::executed)
        .unwrap_err()
}

#[test]
fn a_refusing_required_producer_refuses_its_whole_commit_and_leaves_no_half_state() {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    let before = editor.pin().unwrap().commit();
    let refused = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Panel::WIDTH, 0)?;
            w.insert(Panel {
                width: 1,
                height: 1,
                cost: 1,
            })
        })
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(&refused, Error::ProducerRefused(refused) if refused.of::<UnitPrice>().unwrap().unwrap() == Unpriced::EmptyPanel),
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
    assert_eq!(after.produced::<Area>(id).unwrap(), Some(12));
}

#[test]
fn required_outputs_settle_together_or_not_at_all() {
    let (_home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Panel::WIDTH, 5)?;
            w.set(id, Panel::HEIGHT, 10)
        })
        .and_then(Acted::executed)
        .unwrap();
    let pinned = editor.pin().unwrap();
    assert_eq!(pinned.produced::<Area>(id).unwrap(), Some(50));
    assert_eq!(pinned.produced::<Perimeter>(id).unwrap(), Some(30));
    // The perimeter refuses; the area its partner would have settled to
    // (-5 * 2) never publishes either.
    let refused = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Panel::WIDTH, -5)?;
            w.set(id, Panel::HEIGHT, 2)
        })
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(&refused, Error::ProducerRefused(refused) if refused.of::<Perimeter>().unwrap().unwrap() == Unbounded::NegativePerimeter),
        "{refused}"
    );
    let after = editor.pin().unwrap();
    assert_eq!(after.commit(), pinned.commit());
    assert_eq!(after.produced::<Area>(id).unwrap(), Some(50));
    assert_eq!(after.produced::<Perimeter>(id).unwrap(), Some(30));
}

#[test]
fn a_home_missing_a_required_producer_never_opens() {
    let refused = builder().open().err().unwrap();
    assert!(
        matches!(
            refused,
            Error::ProducerUnregistered {
                producer: "sheet.unit_price"
            }
        ),
        "{refused}"
    );
    assert_eq!(refused.spec().code, "HOST_PRODUCER_UNREGISTERED");
    let refused = Home::<Sheet>::open(RamMedia::new(&RamDisk::new()), config())
        .err()
        .unwrap();
    // Nothing answers what the sheet may be asked either.
    assert!(matches!(refused, Error::RecipeBinding { .. }), "{refused}");
}

#[test]
fn a_produced_output_is_disclosed_like_the_fields_it_reads() {
    let (home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    // Only the unit price reads cost. Area remains visible beside it.
    let viewer = principal(&home, "viewer", VIEWER);
    let seen = viewer.pin().unwrap();
    assert_eq!(seen.view(id).unwrap().cost, Disclosed::Withheld);
    let withheld = seen.produced::<UnitPrice>(id).err().unwrap();
    assert!(
        matches!(
            withheld,
            Error::Withheld {
                field: "sheet.unit_price"
            }
        ),
        "{withheld}"
    );
    assert_eq!(seen.produced::<Area>(id).unwrap(), Some(12));
    // A stranger sees neither the row nor its output: hidden is absent.
    let stranger = principal(&home, "stranger", &[]);
    let hidden = stranger.pin().unwrap().produced::<Area>(id);
    let hidden = hidden.err().unwrap();
    let absent = insert(&editor, (1, 1));
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(absent))
        .and_then(Acted::executed)
        .unwrap();
    let missing = editor.pin().unwrap().produced::<Area>(absent);
    let missing = missing.err().unwrap();
    assert!(matches!(hidden, Error::NotFound(_)) && matches!(missing, Error::NotFound(_)));
    let scrub = |err: &Error, who: EntityId| err.to_string().replace(&who.to_string(), "<id>");
    assert_eq!(
        (hidden.spec(), scrub(&hidden, id.id())),
        (missing.spec(), scrub(&missing, absent.id()))
    );
}

#[test]
fn a_producer_reading_beyond_its_subject_row_never_discloses_what_it_read() {
    // Reading another entity is refused when the home opens: its output
    // would be disclosed with the panel, under the panel's scope alone.
    let media = RamMedia::new(&RamDisk::new());
    let refused = (Home::<Priced>::builder(media, config()))
        .produce::<ListPrice>(|reads, id| Ok(reads.field(id, Panel::WIDTH)?))
        .open()
        .err()
        .unwrap();
    assert!(
        matches!(
            &refused,
            Error::Unsupported {
                item: "sheet.list_price",
                ..
            }
        ),
        "{refused}"
    );
    // Reading another row of its own entity, which may live in another
    // scope, refuses the commit that would settle it.
    let neighbour = builder().produce::<UnitPrice>(|reads, id| {
        let subject = id.id();
        let other = EntityId::new(subject.table(), subject.slot() ^ 1, 0);
        let other = EntityRef::<Panel>::new(other).unwrap();
        Ok(reads.field(other, Panel::COST)?)
    });
    let (home, _) = neighbour.open().unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let refused = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(Panel {
                width: 1,
                height: 1,
                cost: 1,
            })
        })
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(
            &refused,
            Error::ProducerDefect {
                defect: ProducerDefect::OutsideClass,
                ..
            }
        ),
        "{refused}"
    );
}

#[test]
fn a_producer_reading_a_secret_field_never_registers() {
    // Its output would be disclosed as merely sensitive, unsealing what
    // the secret field keeps sealed: the declaration itself refuses, so no
    // home opens it.
    let refused = ProgramDecl::of::<Lockers>().map(|_| ()).unwrap_err();
    assert!(
        matches!(&refused, DeclError::InvalidDeclaration { item, .. } if item == "sheet.locked"),
        "{refused}"
    );
    let media = RamMedia::new(&RamDisk::new());
    let opened = (Home::<Lockers>::builder(media, config()))
        .produce::<Locked>(|reads, id| Ok(i64::from(reads.scoped::<LockerCode>().exists(id)?)))
        .open()
        .map(|_| ())
        .unwrap_err();
    assert!(
        matches!(&opened, Error::Declaration(inner) if **inner == refused),
        "{opened}"
    );
}
mod causes;
