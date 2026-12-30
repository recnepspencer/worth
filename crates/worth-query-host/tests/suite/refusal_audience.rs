//! Who is told why an output failed. A refusal is evidence of what its
//! producer read, so an output of several rows tells only a reader of all of
//! them, and a restricted payload only a reader of the payload. Anyone else
//! learns that nothing was released.

mod steps;

use worth_query_decl::*;
use worth_query_host::{
    Ability, Acted, Disclosed, Draft, Error, GrantTarget, Home, ProducerDefect, ProducerStop,
    RamDisk, RamMedia, Run, ScopeKey, Session,
};
use worth_store::Media;

use super::fixture::{config, grant, principal, EDITED_ELSEWHERE, OWNER, SCOPE};

type Note = BoundedString<65536>;

#[derive(WorthSchema)]
#[worth(entity = "quarry.beam")]
pub struct Beam {
    pub bay: u64,
    /// The length of the note a survey of a knotted beam refuses with.
    pub knots: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "quarry.wall")]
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

#[derive(WorthManagedIndex)]
#[worth(index = "quarry.beams", on = Beam, ordered(bay))]
pub struct Beams;

#[derive(WorthManagedIndex)]
#[worth(index = "quarry.walls", on = Wall, ordered(bay))]
pub struct Walls;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "quarry.unborne")]
pub enum Unborne {
    #[worth(say = "the wall is cracked: {note}")]
    Cracked { note: Note },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "quarry.unpriced")]
pub enum Unpriced {
    #[worth(say = "the quote is disputed: {note}")]
    Disputed { note: Note },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "quarry.unsurveyed")]
pub enum Unsurveyed {
    #[worth(say = "the beam is knotted: {note}")]
    Knotted { note: Note },
}

#[derive(WorthSettledRow)]
#[worth(settled = "quarry.bearing", key(beam, wall), witnessed_by(beam, wall))]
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
    pairs = "quarry.bear", refusal = Unborne, left = Beams, right = Walls, row = Bearing,
    reads(Wall::{BAY, CRACKS, REPORT}), detail = BearingPrice
)]
pub struct Bear;

#[derive(WorthProducer)]
#[worth(
    producer = "quarry.survey", subject = Beam, output = u64, refusal = Unsurveyed,
    reads(Beam::KNOTS)
)]
pub struct Survey;

#[derive(WorthAction)]
#[worth(action = "quarry.build", writes(Beam, Wall))]
pub struct Build {}

worth_program! {
    pub struct Quarry;
    name: "quarry.program", entities: [Beam, Wall], indexes: [Beams, Walls],
    settled: [Bearing], pair_producers: [Bear], producers: [Survey], actions: [Build],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn note(length: u64) -> Note {
    Note::new("x".repeat(usize::try_from(length).unwrap())).unwrap()
}

fn open(disk: &RamDisk) -> Home<Quarry> {
    Home::<Quarry>::builder(RamMedia::new(disk), config())
        .produce_pairs_with_detail::<Bear>(
            |reads, _, wall| {
                reads.field(wall, Wall::REPORT)?;
                match reads.field(wall, Wall::CRACKS)? {
                    0 => Ok(Some(BearingOpen {
                        bay: reads.field(wall, Wall::BAY)?,
                    })),
                    cracks => Err(Unborne::Cracked { note: note(cracks) }.into()),
                }
            },
            |reads, _, wall, _| match reads.field(wall, Wall::QUOTE)? {
                UNQUOTABLE => Err(ProducerStop::from(worth_exec::Error::Cancelled).into()),
                quote if quote < 0 => {
                    let note = note(quote.unsigned_abs());
                    Err(Unpriced::Disputed { note }.into())
                }
                quote => Ok(quote),
            },
        )
        .produce::<Survey>(|reads, beam| match reads.field(beam, Beam::KNOTS)? {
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
    let (beam, wall) = build(&foreman, |d| {
        let beam = d.in_scope(SCOPE).insert(Beam { bay: 1, knots: 0 })?;
        let wall = d.in_scope(wall.scope).insert(Wall {
            bay: 2,
            cracks: wall.cracks,
            report: Note::new(wall.report.clone()).unwrap(),
            quote: wall.quote,
        })?;
        Ok((beam, wall))
    })
    .unwrap();
    Site {
        home,
        foreman,
        beam,
        wall,
    }
}

fn build<R>(
    session: &Session<Quarry>,
    write: impl FnMut(&mut Draft<'_, Quarry, Build>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act::<Build, _>(Run::Fresh, session.principal(), None, write)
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
        build(by, |d| d.set(self.beam, Beam::BAY, 2))
    }

    /// All that one who may not be told comes by: the refusal of its commit
    /// and of its preview, and the pairs it is shown after.
    fn told(&self, session: &Session<Quarry>) -> String {
        let refused = self.bear(session).unwrap_err();
        assert!(matches!(refused, Error::ReleaseUnavailable), "{refused:?}");
        let previewed = session.preview_act::<Build, _, _>(
            session.principal(),
            None,
            |d| d.set(self.beam, Beam::BAY, 2),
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
        let (rows, gaps) = pin.pairs_of::<Bear>(self.beam).unwrap().into_parts();
        let rows: Vec<_> = rows
            .iter()
            .map(|row| (row.id(), row.value(Bearing::PRICE).unwrap()))
            .collect();
        format!("{rows:?} {gaps:?} {}", pin.rows_projected())
    }

    /// The defect the foreman's commit is refused with, of the beam's pairs.
    fn defect(&self) -> ProducerDefect {
        let refused = self.bear(&self.foreman).unwrap_err();
        let Error::ProducerDefect {
            producer,
            subject,
            defect,
        } = refused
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
        build(&site.foreman, |d| d.set(site.wall, Wall::QUOTE, disputed)).unwrap();
        told.push(site.shown(&clerk));
        // The clerk's own commit settles the hidden note again.
        for bay in [3, 2] {
            let moved = build(&clerk, |d| {
                d.set(site.beam, Beam::BAY, bay)?;
                d.set(site.wall, Wall::BAY, bay)
            });
            told.push(format!("{moved:?} {}", site.shown(&clerk)));
        }
        let pin = site.foreman.pin().unwrap();
        let page = pin.pairs_of::<Bear>(site.beam).unwrap();
        let price = page.complete().unwrap()[0].value(Bearing::PRICE).unwrap();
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

/// Two walls fail one beam, and the hidden one may settle first or last.
#[test]
fn a_hidden_pair_never_answers_for_the_one_its_reader_sees() {
    for hidden_first in [true, false] {
        let mut walls = [(Standing::hidden(), 5000), (Standing::sound(), 6000)];
        if !hidden_first {
            walls.reverse();
        }
        let [first, second] = walls.map(|(standing, cracks)| Standing { cracks, ..standing });
        let site = site(&RamDisk::new(), first);
        let another = build(&site.foreman, |d| {
            d.in_scope(second.scope).insert(Wall {
                bay: 2,
                cracks: second.cracks,
                report: note(0),
                quote: 7,
            })
        });
        assert_ne!(another.unwrap(), site.wall);
        let told = site.bear(&site.session("clerk", CLERK)).unwrap_err();
        assert!(
            matches!(
                told,
                Error::ProducerDefect {
                    defect: ProducerDefect::RefusalTooLarge { bytes: 6000.. },
                    ..
                }
            ),
            "{told:?}"
        );
    }
}

/// Neither branch holds the pair that landing one on the other makes.
#[test]
fn a_merge_preview_is_told_nothing_of_a_pair_with_a_hidden_end() {
    let reviewed = [0, 5000].map(|cracks| {
        let standing = Standing {
            cracks,
            ..Standing::hidden()
        };
        let site = site(&RamDisk::new(), standing);
        let clerk = site.session("clerk", &[CLERK, &[Ability::Merge]].concat());
        let branches = site.foreman.branches();
        let source = branches.create("moved").unwrap();
        branches.switch(source).unwrap();
        build(&site.foreman, |d| d.set(site.beam, Beam::BAY, 3)).unwrap();
        branches.switch(worth_query_host::MAIN).unwrap();
        build(&site.foreman, |d| d.set(site.wall, Wall::BAY, 3)).unwrap();
        let seen = branches
            .review(source)
            .map(|review| review.conflicts().len());
        match cracks {
            0 => assert_eq!(seen.unwrap(), 0),
            _ => assert!(
                matches!(seen, Err(Error::ProducerDefect { .. })),
                "{seen:?}"
            ),
        }
        let review = clerk.branches().review(source).unwrap();
        format!("{:?}", review.conflicts())
    });
    assert_eq!(reviewed[0], reviewed[1]);
}

/// The price fails after the pair is decided. Its reader must see both ends
/// and the price.
#[test]
fn a_failed_price_is_told_only_to_a_reader_of_both_ends_and_the_price() {
    let failed = |standing: Standing| Standing {
        quote: UNQUOTABLE,
        ..standing
    };
    let hidden = site(&RamDisk::new(), failed(Standing::hidden()));
    let open = site(&RamDisk::new(), failed(Standing::sound()));
    let cracked = Standing {
        cracks: 5000,
        ..Standing::hidden()
    };
    let cracked = site(&RamDisk::new(), cracked);
    // Neither end's reader can tell which stage of a hidden pair failed.
    let of_beam = hidden.told(&hidden.session("buyer", BUYER));
    assert_eq!(of_beam, cracked.told(&cracked.session("buyer", BUYER)));
    open.told(&open.session("clerk", CLERK));
    for site in [&hidden, &open] {
        assert_eq!(site.defect(), ProducerDefect::LocalStopEscaped);
    }
    let told = open.bear(&open.session("buyer", BUYER)).unwrap_err();
    assert!(
        matches!(
            told,
            Error::ProducerDefect {
                defect: ProducerDefect::LocalStopEscaped,
                ..
            }
        ),
        "{told:?}"
    );
}

/// The wall's report is kept outside its row and rots there.
#[test]
fn a_pair_with_a_hidden_end_never_says_that_storage_failed() {
    let report = "seen only by those who see the wall ".repeat(1000);
    let refused = [Standing::hidden(), Standing::sound()].map(|standing| {
        let disk = RamDisk::new();
        let standing = Standing {
            report: report.clone(),
            ..standing
        };
        let site = site(&disk, standing);
        let clerk = site.session("clerk", CLERK).principal();
        let (beam, foreman) = (site.beam, site.foreman.principal());
        site.home.checkpoint().unwrap();
        drop(site);
        rot(&disk, report.as_bytes());
        let home = open(&disk);
        [clerk, foreman].map(|who| {
            let session = home.session(who).unwrap();
            build(&session, |d| d.set(beam, Beam::BAY, 2)).unwrap_err()
        })
    });
    let [[hidden, foreman], [shown, _]] = refused;
    assert!(matches!(hidden, Error::ReleaseUnavailable), "{hidden:?}");
    // A reader of both ends is told which chunk is damaged.
    for told in [foreman, shown] {
        assert!(format!("{told:?}").contains("CorruptBlob"), "{told:?}");
    }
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

#[test]
fn an_oversized_refusal_is_a_defect_of_the_output_its_reader_sees() {
    let site = site(&RamDisk::new(), Standing::sound());
    let clerk = site.session("clerk", CLERK);
    let knot = |knots| build(&clerk, |d| d.set(site.beam, Beam::KNOTS, knots)).unwrap_err();
    let Error::ProducerRefused(refused) = knot(4000) else {
        panic!("a note within the bound is the producer's own")
    };
    let evidence = Unsurveyed::Knotted { note: note(4000) };
    assert_eq!(refused.of::<Survey>().unwrap().unwrap(), evidence);
    let framed = |length| {
        let refused = knot(length);
        let Error::ProducerDefect {
            producer: "quarry.survey",
            subject,
            defect: ProducerDefect::RefusalTooLarge { bytes },
        } = refused
        else {
            panic!("{refused:?}")
        };
        assert_eq!(subject, site.beam.id());
        bytes
    };
    let bytes = framed(5000);
    assert!(bytes > 5000);
    assert_eq!(framed(5001), bytes + 1);
}
