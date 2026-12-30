//! Two producers each emit a named peg while the other's peg stands, or
//! while it does not. Settled names wake each in turn, so a tilted board
//! never settles: the commit refuses at once, even where an index over the
//! emitted pegs stages every settlement. The left peg stands at a height
//! an unranked scalar derives from the board alone, which settles for the
//! writer waiting on it although the writer's names are still to settle.
use super::fixture::{config, principal, OWNER};
use crate::suite::fixture::Ordinal;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthManagedIndex,
    WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, EntityName, Error, Home, NamePlan, NameSelection, ProducerReads, RamDisk, RamMedia,
    ResolvedName, Run, Session, Unproduced,
};

#[derive(WorthSchema)]
#[worth(entity = "seesaw.board")]
pub struct Board {
    pub tilted: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "seesaw.left_peg", disclosed_with = Board, via=board, local_key=Ordinal)]
pub struct LeftPeg {
    pub board: EntityRef<Board>,
    pub height: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "seesaw.right_peg", disclosed_with = Board, via=board, local_key=Ordinal)]
pub struct RightPeg {
    pub board: EntityRef<Board>,
}

/// Orders the emitted left pegs, so both producers read a dynamic index.
#[derive(WorthManagedIndex)]
#[worth(index = "seesaw.heights", on = LeftPeg, ordered(height))]
pub struct Heights;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "seesaw.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "seesaw.left_names", entity = LeftPeg, role = Role)]
pub struct LeftNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "seesaw.right_names", entity = RightPeg, role = Role)]
pub struct RightNames;

#[derive(WorthQuery)]
#[worth(query = "seesaw.lefts", from = LeftPeg, public, order_by(board))]
pub struct Lefts;

#[derive(WorthQuery)]
#[worth(query = "seesaw.rights", from = RightPeg, public, order_by(board))]
pub struct Rights;

/// Stands its peg unless the board is tilted and the right peg stands.
#[derive(WorthProducer)]
#[worth(producer = "seesaw.lift", evaluation = fresh, output = u64, reads(Board, RightPeg),
        required, emits(LeftPeg))]
pub struct Lift;

/// Stands its peg unless the board is tilted and the left peg is down.
#[derive(WorthProducer)]
#[worth(producer = "seesaw.follow", evaluation = fresh, output = u64, reads(Board, LeftPeg),
        required, emits(RightPeg))]
pub struct Follow;

/// The height the left peg stands at, from the board alone.
#[derive(WorthProducer)]
#[worth(producer = "seesaw.height", evaluation = fresh, output = u64, reads(Board), required)]
pub struct Height;

#[derive(WorthAction)]
#[worth(action = "seesaw.tilt", writes(Board))]
pub struct Tilt {}

worth_program! {
    pub struct Seesaw;
    name: "seesaw.core",
    entities: [Board, LeftPeg, RightPeg],
    indexes: [Heights],
    actions: [Tilt],
    producers: [Lift, Follow, Height],
    queries: [Lefts, Rights],
    naming: [LeftNames, RightNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The pegs' names once both stand, and how often either producer ran.
#[derive(Default)]
struct Watch {
    names: Mutex<[Option<EntityName>; 2]>,
    runs: AtomicUsize,
}

impl Watch {
    /// Whether the board is tilted and peg `at` stands.
    fn tilted_on(
        &self,
        r: &mut ProducerReads<'_, '_, '_>,
        board: EntityRef<Board>,
        at: usize,
    ) -> Result<Option<bool>, Unproduced> {
        self.runs.fetch_add(1, SeqCst);
        let tilted = r.field(board, Board::TILTED)?;
        let name = self.names.lock().unwrap()[at];
        match name.filter(|_| tilted) {
            Some(name) => Ok(Some(matches!(
                r.resolve_name(name, NameSelection::Exact)?,
                ResolvedName::Exact(_)
            ))),
            None => Ok(None),
        }
    }
}

fn open(watch: &Arc<Watch>) -> Home<Seesaw> {
    let (left, right) = (watch.clone(), watch.clone());
    Home::<Seesaw>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Lift, Board>(move |r, board, rows| {
            let height = r.produced::<Height, _>(board)?.unwrap_or_default();
            if left.tilted_on(r, board, 1)? != Some(true) {
                let peg = rows.put(Ordinal(0), NewLeftPeg { height })?;
                rows.name(peg, NamePlan::birth::<LeftNames>(&Ordinal(0)))?;
            }
            Ok(0)
        })
        .produce_rows::<Follow, Board>(move |r, board, rows| {
            if right.tilted_on(r, board, 0)? != Some(false) {
                let peg = rows.put(Ordinal(0), NewRightPeg {})?;
                rows.name(peg, NamePlan::birth::<RightNames>(&Ordinal(1)))?;
            }
            Ok(0)
        })
        .produce::<Height, Board>(|r, board| Ok(2 + u64::from(r.field(board, Board::TILTED)?)))
        .open()
        .unwrap()
        .0
}

fn set(s: &Session<Seesaw>, board: EntityRef<Board>, tilted: bool) -> Result<(), Error> {
    s.act::<Tilt, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(board, Board::TILTED, tilted)
    })
    .and_then(Acted::executed)
    .map(drop)
}

#[test]
fn names_that_wake_each_other_forever_refuse_the_commit_at_once() {
    let watch = Arc::new(Watch::default());
    let home = open(&watch);
    let who = principal(&home, "player", OWNER);
    let s = home.session(who).unwrap();
    let (board, _) = s
        .act::<Tilt, _>(Run::Fresh, who, None, |d| d.insert(Board { tilted: false }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let left = pin.query(Lefts).unwrap().rows()[0].id().unwrap().id();
    let right = pin.query(Rights).unwrap().rows()[0].id().unwrap().id();
    *watch.names.lock().unwrap() = [left, right].map(|peg| pin.name_of(peg).unwrap());
    let before = (pin.commit(), watch.runs.load(SeqCst));
    let refused = set(&s, board, true).unwrap_err();
    let Error::Relational(inner) = &refused else {
        panic!("{refused:?}");
    };
    assert!(
        matches!(
            **inner,
            worth_relational::Error::Schema("cyclic emitted subject dependency")
        ),
        "{inner:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before.0);
    // Refused within a few settlements, not after thousands.
    let runs = watch.runs.load(SeqCst) - before.1;
    assert!(runs < 32, "{runs}");
    // Level again, the board settles.
    set(&s, board, false).unwrap();
}

#[test]
fn a_writer_held_for_its_names_still_reads_the_scalar_it_waits_on() {
    let home = open(&Arc::new(Watch::default()));
    let who = principal(&home, "player", OWNER);
    let s = home.session(who).unwrap();
    s.act::<Tilt, _>(Run::Fresh, who, None, |d| d.insert(Board { tilted: false }))
        .and_then(Acted::executed)
        .expect("a level board settles its scalar before the peg that reads it");
    let pin = s.pin().unwrap();
    let page = pin.query(Lefts).unwrap();
    let peg = pin.row(page.rows()[0].id().unwrap()).unwrap();
    assert_eq!(peg.height, 2);
}
