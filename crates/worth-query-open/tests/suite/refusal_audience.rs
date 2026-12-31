//! Who is told why an output failed. A refusal is evidence of what its
//! producer read, so an output of several rows tells only a reader of all of
//! them, and a restricted payload only a reader of the payload. Anyone else
//! learns that nothing was released.

use worth_query_ops::OpsReadExt;
use worth_relational::ProducerDefect;
mod steps;

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{Acted, Draft, Error, GrantTarget, Home, Run, Session};
use worth_query_open::{ProducerStop, RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_store::Media;

use super::fixture::{config, grant, principal, EDITED_ELSEWHERE, OWNER, SCOPE};

type Note = BoundedString<65536>;

#[derive(WorthEntity)]
#[worth(name = "quarry.beam")]
pub struct Beam {
    pub bay: u64,
    /// The length of the note a survey of a knotted beam refuses with.
    pub knots: u64,
}

#[derive(WorthEntity)]
#[worth(name = "quarry.wall")]
pub struct Wall {
    pub bay: u64,
    /// The length of the note a cracked wall refuses a beam with.
    pub cracks: u64,
    pub report: Note,
    /// Below zero, the length of the note that disputes the price.
    #[worth(sensitive)]
    pub quote: i64,
}

/// A quote whose price stops on work of its own.
const UNQUOTABLE: i64 = i64::MIN;

#[derive(WorthIndex)]
#[worth(name = "quarry.beams", on = Beam, ordered(bay))]
pub struct Beams;

#[derive(WorthIndex)]
#[worth(name = "quarry.walls", on = Wall, ordered(bay))]
pub struct Walls;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "quarry.unborne")]
pub enum Unborne {
    #[worth(say = "the wall is cracked: {note}")]
    Cracked { note: Note },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "quarry.unpriced")]
pub enum Unpriced {
    #[worth(say = "the quote is disputed: {note}")]
    Disputed { note: Note },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "quarry.unsurveyed")]
pub enum Unsurveyed {
    #[worth(say = "the beam is knotted: {note}")]
    Knotted { note: Note },
}

#[derive(WorthSettledRow)]
#[worth(name = "quarry.bearing", key(beam, wall), witnessed_by(beam, wall))]
pub struct Bearing {
    pub beam: EntityRef<Beam>,
    pub wall: EntityRef<Wall>,
    pub bay: u64,
    #[worth(sensitive)]
    pub price: Detailed<i64, Unpriced>,
}

#[derive(WorthReads)]
#[worth(reads(Wall::QUOTE))]
pub struct BearingPrice;

#[derive(WorthPairProducer)]
#[worth(
    name = "quarry.bear", refusal = Unborne, left = Beams, right = Walls, row = Bearing,
    reads(Wall::{BAY, CRACKS, REPORT}), detail = BearingPrice
)]
pub struct Bear;

#[derive(WorthProducer)]
#[worth(
    name = "quarry.survey", subject = Beam, output = u64, refusal = Unsurveyed,
    reads(Beam::KNOTS)
)]
pub struct Survey;

#[worth_query_host::action(name = "quarry.seed_site", writes(Beam, Wall))]
pub fn seed_site(
    d: &mut Draft<'_, Quarry, SeedSite>,
    wall_scope: ScopeKey,
    cracks: u64,
    report: Note,
    quote: i64,
) -> Result<(EntityRef<Beam>, EntityRef<Wall>), Error> {
    let beam = d.in_scope(SCOPE).insert(Beam { bay: 1, knots: 0 })?;
    let wall = d.in_scope(wall_scope).insert(Wall {
        bay: 2,
        cracks,
        report,
        quote,
    })?;
    Ok((beam, wall))
}

#[worth_query_host::action(name = "quarry.insert_wall", writes(Wall))]
pub fn insert_wall(
    d: &mut Draft<'_, Quarry, InsertWall>,
    scope: ScopeKey,
    bay: u64,
    cracks: u64,
    report: Note,
    quote: i64,
) -> Result<EntityRef<Wall>, Error> {
    d.in_scope(scope).insert(Wall {
        bay,
        cracks,
        report,
        quote,
    })
}

#[worth_query_host::action(name = "quarry.set_beam_bay", writes(Beam))]
pub fn set_beam_bay(
    d: &mut Draft<'_, Quarry, SetBeamBay>,
    beam: EntityRef<Beam>,
    bay: u64,
) -> Result<(), Error> {
    d.set(beam, Beam::BAY, bay)
}

#[worth_query_host::action(name = "quarry.set_wall_bay", writes(Wall))]
pub fn set_wall_bay(
    d: &mut Draft<'_, Quarry, SetWallBay>,
    wall: EntityRef<Wall>,
    bay: u64,
) -> Result<(), Error> {
    d.set(wall, Wall::BAY, bay)
}

#[worth_query_host::action(name = "quarry.move_both_bays", writes(Beam, Wall))]
pub fn move_both_bays(
    d: &mut Draft<'_, Quarry, MoveBothBays>,
    beam: EntityRef<Beam>,
    wall: EntityRef<Wall>,
    bay: u64,
) -> Result<(), Error> {
    d.set(beam, Beam::BAY, bay)?;
    d.set(wall, Wall::BAY, bay)
}

#[worth_query_host::action(name = "quarry.set_wall_quote", writes(Wall))]
pub fn set_wall_quote(
    d: &mut Draft<'_, Quarry, SetWallQuote>,
    wall: EntityRef<Wall>,
    quote: i64,
) -> Result<(), Error> {
    d.set(wall, Wall::QUOTE, quote)
}

#[worth_query_host::action(name = "quarry.set_beam_knots", writes(Beam))]
pub fn set_beam_knots(
    d: &mut Draft<'_, Quarry, SetBeamKnots>,
    beam: EntityRef<Beam>,
    knots: u64,
) -> Result<(), Error> {
    d.set(beam, Beam::KNOTS, knots)
}

worth_program! {
    pub struct Quarry;
    name: "quarry.program",


    declare: [
        Bear, Beams, Walls, Beam, Wall, Bearing, Survey,
        SeedSite, InsertWall, SetBeamBay, SetWallBay, MoveBothBays, SetWallQuote, SetBeamKnots
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn note(length: u64) -> Note {
    Note::new("x".repeat(usize::try_from(length).unwrap())).unwrap()
}

fn open(disk: &RamDisk) -> Home<Quarry> {
    worth_query_open::HomeBuilder::<Quarry>::new(RamMedia::new(disk), config())
        .bind_pair_producer::<Bear>(
            |reads, _, wall| {
                reads.read_field(wall, Wall::REPORT)?;
                match reads.read_field(wall, Wall::CRACKS)? {
                    0 => Ok(Some(BearingOpen {
                        bay: reads.read_field(wall, Wall::BAY)?,
                    })),
                    cracks => Err(Unborne::Cracked { note: note(cracks) }.into()),
                }
            },
            Box::new(
                |reads, _, wall, _| match reads.read_field(wall, Wall::QUOTE)? {
                    UNQUOTABLE => Err(ProducerStop::from(worth_exec::Error::Cancelled).into()),
                    quote if quote < 0 => {
                        let note = note(quote.unsigned_abs());
                        Err(Unpriced::Disputed { note }.into())
                    }
                    quote => Ok(quote),
                },
            ),
        )
        .bind_producer::<Survey>(|reads, beam| match reads.read_field(beam, Beam::KNOTS)? {
            0 => Ok(0),
            knots => Err(Unsurveyed::Knotted { note: note(knots) }.into()),
        })
        .open()
        .unwrap()
        .0
}

/// The wall a beam is moved over, in a scope and with inputs of its own.
#[derive(Clone)]
struct Standing {
    scope: ScopeKey,
    cracks: u64,
    quote: i64,
    report: String,
}

impl Standing {
    fn sound() -> Self {
        Self {
            scope: SCOPE,
            cracks: 0,
            quote: 7,
            report: String::new(),
        }
    }

    fn hidden() -> Self {
        Self {
            scope: EDITED_ELSEWHERE[0],
            ..Self::sound()
        }
    }
}

struct Site {
    home: Home<Quarry>,
    /// Sees every row and field.
    foreman: Session<Quarry>,
    beam: EntityRef<Beam>,
    wall: EntityRef<Wall>,
}

/// A beam in bay 1 and a wall standing in bay 2.
fn site(disk: &RamDisk, wall: Standing) -> Site {
    let home = open(disk);
    let foreman = principal(&home, "foreman", OWNER);
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    grant(&home, ("foreman elsewhere", foreman), OWNER, elsewhere);
    let foreman = home.session(foreman).unwrap();
    let (beam, wall) = act(
        &foreman,
        SeedSite {
            wall_scope: wall.scope,
            cracks: wall.cracks,
            report: Note::new(wall.report).unwrap(),
            quote: wall.quote,
        },
    )
    .unwrap();
    Site {
        home,
        foreman,
        beam,
        wall,
    }
}

fn act<A>(session: &Session<Quarry>, input: A) -> Result<A::Output, Error>
where
    Quarry: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Quarry, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

const CLERK: &[Ability] = &[Ability::Read, Ability::Write];
/// One who may read prices, on whatever rows the shared scope holds.
const BUYER: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];

impl Site {
    fn session(&self, name: &str, rights: &[Ability]) -> Session<Quarry> {
        self.home
            .session(principal(&self.home, name, rights))
            .unwrap()
    }

    /// Moves the beam over the wall, so that the two are paired.
    fn bear(&self, by: &Session<Quarry>) -> Result<(), Error> {
        act(
            by,
            SetBeamBay {
                beam: self.beam,
                bay: 2,
            },
        )
    }

    /// All that one who may not be told comes by: the refusal of its commit
    /// and of its preview, and the pairs it is shown after.
    fn told(&self, session: &Session<Quarry>) -> String {
        let refused = self.bear(session).unwrap_err();
        assert!(
            matches!(refused, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{refused:?}"
        );
        let previewed = session.preview(
            Run::fresh(SetBeamBay {
                beam: self.beam,
                bay: 2,
            }),
            |(), _| Ok(()),
        );
        format!(
            "{refused:?} {refused} {:?} {previewed:?} {}",
            refused.kind(),
            self.shown(session)
        )
    }

    fn shown(&self, session: &Session<Quarry>) -> String {
        let pin = session.pin().unwrap();
        let (rows, gaps) = pin
            .pairs::<Bear>(worth_query_ops::PairQuery::Left(self.beam))
            .unwrap()
            .into_parts();
        let rows: Vec<_> = rows
            .iter()
            .map(|row| (row.0, row.1.value(Bearing::PRICE).unwrap()))
            .collect();
        format!("{rows:?} {gaps:?} {}", pin.rows_projected())
    }

    /// The defect the foreman's commit is refused with, of the beam's pairs.
    fn defect(&self) -> ProducerDefect {
        let refused = self.bear(&self.foreman).unwrap_err();
        let worth_query_runtime::ErrorInner::ProducerDefect {
            producer,
            subject,
            defect,
        } = worth_query_runtime::error_into_inner(refused.clone())
        else {
            panic!("{refused:?}")
        };
        assert_eq!((producer, subject), ("quarry.bear", self.beam.id()));
        defect
    }
}

/// Sizes about the bound every open refusal keeps, and past it.
const NOTES: [u64; 3] = [12, 5000, 60_000];

#[test]
fn a_disputed_price_lands_whatever_the_length_of_its_restricted_note() {
    let told = NOTES.map(|length| {
        let site = site(&RamDisk::new(), Standing::sound());
        let clerk = site.session("clerk", CLERK);
        site.bear(&site.foreman).unwrap();
        let disputed = -i64::try_from(length).unwrap();
        let mut told = vec![site.shown(&clerk)];
        act(
            &site.foreman,
            SetWallQuote {
                wall: site.wall,
                quote: disputed,
            },
        )
        .unwrap();
        told.push(site.shown(&clerk));
        // The clerk's own commit settles the hidden note again.
        for bay in [3, 2] {
            let moved = act(
                &clerk,
                MoveBothBays {
                    beam: site.beam,
                    wall: site.wall,
                    bay,
                },
            );
            told.push(format!("{moved:?} {}", site.shown(&clerk)));
        }
        let pin = site.foreman.pin().unwrap();
        let page = pin
            .pairs::<Bear>(worth_query_ops::PairQuery::Left(site.beam))
            .unwrap();
        let price = page.complete().unwrap()[0].1.value(Bearing::PRICE).unwrap();
        let note = note(length);
        let failed = Detailed::Failed(Unpriced::Disputed { note });
        assert_eq!(price, Disclosed::Present(failed));
        told
    });
    assert!(told[0].iter().all(|told| told.contains("Withheld")));
    assert_eq!(told[0], told[1]);
    assert_eq!(told[0], told[2]);
}

#[test]
fn a_pair_with_a_hidden_end_never_says_that_its_note_was_too_long() {
    let told = [5000, 6000].map(|cracks| {
        let standing = Standing {
            cracks,
            ..Standing::hidden()
        };
        let site = site(&RamDisk::new(), standing);
        let told = site.told(&site.session("clerk", CLERK));
        let ProducerDefect::RefusalTooLarge { bytes } = site.defect() else {
            panic!("{:?}", site.defect())
        };
        assert!(u64::try_from(bytes).unwrap() > cracks);
        told
    });
    assert_eq!(told[0], told[1]);
}

fn rot(disk: &RamDisk, bytes: &[u8]) {
    let names = RamMedia::new(disk).list("blobs/segments").unwrap();
    let mut rotten = 0;
    for name in names {
        let file = format!("blobs/segments/{name}");
        let held = disk.contents(&file).unwrap_or_default();
        let found = held.windows(32).position(|seen| *seen == bytes[..32]);
        if let Some(at) = found {
            assert!(disk.corrupt(&file, at, &[held[at] ^ 1]));
            rotten += 1;
        }
    }
    assert!(rotten > 0, "the report is on the disk");
}

mod redaction;
