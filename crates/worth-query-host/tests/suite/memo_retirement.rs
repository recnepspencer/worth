//! Storage maintenance forgets durable memo rows no reading can use again,
//! and the oldest past the budget. Every other memo stays warm, every
//! governed row and branch stays as it was, and a forgotten reading
//! computes the same answer again.

use std::cell::RefCell;

use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Entity, EntityRef, Producer, RebacPolicy,
    WorthAction, WorthProducer, WorthProgram, WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, Confined, Error, Home, HomeConfig, InlineBytes, MemoBudget, MemoRetirement,
    MemoSweepLimits, PinnedSnapshot, RamDisk, RamMedia, Reading, Run, Session, MAIN,
};

use super::fixture::{config, principal, OWNER};

mod blobs;
mod budget;
mod histories;
mod maintenance;
mod open_readers;

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "press.plate")]
pub struct Plate {
    pub size: i64,
}

#[derive(WorthAction)]
#[worth(action = "press.cut", writes(Plate))]
pub struct Cut {}

/// Long enough that every output spills to a blob.
type Sheet = InlineBytes;

#[derive(WorthProducer)]
#[worth(producer = "press.render", evaluation = fresh, output = Sheet, reads(Plate))]
pub struct Render;

#[derive(WorthProducer)]
#[worth(producer = "press.render", version = 2, evaluation = fresh, output = Sheet, reads(Plate))]
pub struct RevisedRender;

#[derive(WorthProducer)]
#[worth(producer = "press.weigh", evaluation = fresh, output = i64, reads(Plate))]
pub struct Weigh;

/// Weighs the rendered sheet, so its memo depends on the render's.
#[derive(WorthProducer)]
#[worth(producer = "press.quote", evaluation = fresh, output = i64, reads(Plate))]
pub struct Quote;

macro_rules! press {
    ($program:ident, $version:literal, $render:ident) => {
        worth_program! {
            pub struct $program;
            name: "press.floor", version: $version,
            entities: [Plate], actions: [Cut], producers: [$render, Weigh, Quote],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    };
}

press!(Press, 1, Render);
press!(NextPress, 2, Render);
press!(RevisedPress, 1, RevisedRender);

type Id = EntityRef<Plate>;

/// Everything a step may examine in these tests.
const WHOLE: MemoSweepLimits = MemoSweepLimits::new(1024, 1024);

fn open<P: WorthProgram>(disk: &RamDisk, config: HomeConfig) -> Home<P> {
    let config = config.with_max_commit_bytes(64 << 20);
    Home::<P>::open(RamMedia::new(disk), config).unwrap().0
}

/// The home of `disk` closed and reopened with nothing of it in memory.
fn cold<P: WorthProgram, Q: WorthProgram>(disk: &RamDisk, home: Home<P>) -> Home<Q> {
    home.close().unwrap();
    drop(home);
    open(disk, config())
}

fn session<P>(home: &Home<P>) -> Session<P> {
    home.session(principal(home, "presser", OWNER)).unwrap()
}

fn cut<P, T>(
    session: &Session<P>,
    branch: BranchId,
    write: impl FnMut(&mut worth_query_host::Draft<'_, P, Cut>) -> Result<T, Error>,
) -> T
where
    P: Declares<worth_query_decl::Action, Cut>,
{
    session.branches().switch(branch).unwrap();
    let done = session
        .act::<Cut, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed);
    session.branches().switch(MAIN).unwrap();
    done.unwrap().0
}

fn plates<P>(session: &Session<P>, count: i64) -> Vec<Id>
where
    P: Declares<worth_query_decl::Action, Cut> + Declares<Entity, Plate>,
{
    cut(session, MAIN, |d| {
        (0..count).map(|size| d.insert(Plate { size })).collect()
    })
}

fn retire<P>(home: &Home<P>, limits: MemoSweepLimits) -> MemoRetirement {
    home.storage().retire_memos_within_budget(limits).unwrap()
}

fn step(rows_examined: usize, rows_retired: usize) -> MemoRetirement {
    MemoRetirement {
        rows_examined,
        rows_retired,
        more_remaining: false,
    }
}

/// Which plates' readings ran, by size.
#[derive(Default)]
struct Ran(RefCell<Vec<i64>>);

impl Ran {
    fn size<P: Declares<Entity, Plate>>(
        &self,
        reads: &Confined<'_, P>,
        plate: Id,
    ) -> Result<i64, Error> {
        let size = reads.row(plate)?.size;
        self.0.borrow_mut().push(size);
        Ok(size)
    }

    /// Persists the weight of each plate of `pin`.
    fn persist<P>(&self, home: &Home<P>, pin: &PinnedSnapshot<P>, plates: &[Id]) -> Vec<i64>
    where
        P: Declares<Entity, Plate> + Declares<Producer, Weigh>,
    {
        let weigh = |plate: &Id| {
            let rows = [plate.id()];
            let reading = Reading::for_rows(b"weight", &rows);
            home.produce_persisted::<Weigh>(pin, reading, |reads| self.size(reads, *plate))
        };
        plates.iter().map(|plate| weigh(plate).unwrap()).collect()
    }

    /// The weight of each plate as a plain read answers it, saving none.
    fn weights<P>(&self, pin: &PinnedSnapshot<P>, plates: &[Id]) -> Vec<i64>
    where
        P: Declares<Entity, Plate> + Declares<Producer, Weigh>,
    {
        let weigh = |plate: &Id| {
            let rows = [plate.id()];
            let reading = Reading::for_rows(b"weight", &rows);
            pin.produce::<Weigh>(reading, |reads| self.size(reads, *plate))
        };
        plates.iter().map(|plate| weigh(plate).unwrap()).collect()
    }

    /// The sizes whose readings ran since the last call.
    fn take(&self) -> Vec<i64> {
        self.0.take()
    }
}

/// The plates of `session`'s branch head as governed rows.
fn sizes<P: Declares<Entity, Plate>>(session: &Session<P>, plates: &[Id]) -> Vec<i64> {
    let pin = session.pin().unwrap();
    plates.iter().map(|id| pin.row(*id).unwrap().size).collect()
}

const NONE: [i64; 0] = [];

#[test]
fn memos_of_a_superseded_program_version_retire_and_the_installed_versions_stay_warm() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 4);
    ran.persist(&home, &presser.pin().unwrap(), &ids);
    drop(presser);

    let home: Home<NextPress> = cold(&disk, home);
    let presser = session(&home);
    let head = presser.pin().unwrap().commit();
    ran.take();
    ran.persist(&home, &presser.pin().unwrap(), &ids[..2]);
    assert_eq!(ran.take(), [0, 1], "another version's memos answer nothing");
    assert_eq!(retire(&home, WHOLE), step(6, 4));
    assert_eq!(retire(&home, WHOLE), step(2, 0));
    drop(presser);

    let home: Home<NextPress> = cold(&disk, home);
    let presser = session(&home);
    let pin = presser.pin().unwrap();
    assert_eq!(retire(&home, WHOLE), step(2, 0), "retired rows stay gone");
    assert_eq!(ran.weights(&pin, &ids), [0, 1, 2, 3]);
    assert_eq!(ran.take(), [2, 3]);
    assert_eq!(pin.commit(), head);
    assert_eq!(sizes(&presser, &ids), [0, 1, 2, 3]);
}

#[test]
fn a_revised_producer_retires_its_memos_and_those_that_read_through_it() {
    fn quote<P, R>(home: &Home<P>, pin: &PinnedSnapshot<P>, plate: Id) -> i64
    where
        P: Declares<Entity, Plate> + Declares<Producer, Quote> + Declares<Producer, R>,
        R: WorthProducer<Output = Sheet>,
    {
        let rows = [plate.id()];
        let reading = Reading::for_rows(b"quote", &rows);
        home.produce_persisted::<Quote>(pin, reading, |reads| {
            let sheet = reads.produce::<R, _, _>(Reading::for_rows(b"sheet", &rows), |reads| {
                blobs::sheet(reads.row(plate)?.size)
            })?;
            Ok(sheet.as_bytes().len() as i64)
        })
        .unwrap()
    }
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 1);
    let pin = presser.pin().unwrap();
    ran.persist(&home, &pin, &ids);
    let quoted = quote::<Press, Render>(&home, &pin, ids[0]);
    assert_eq!(
        retire(&home, WHOLE),
        step(3, 0),
        "weight, render and quote are current"
    );
    drop((pin, presser));

    let home: Home<RevisedPress> = cold(&disk, home);
    let presser = session(&home);
    assert_eq!(retire(&home, WHOLE), step(3, 2));
    ran.take();
    let pin = presser.pin().unwrap();
    assert_eq!(ran.weights(&pin, &ids), [0]);
    assert_eq!(ran.take(), NONE, "the producer left alone keeps its memo");
    assert_eq!(
        quote::<RevisedPress, RevisedRender>(&home, &pin, ids[0]),
        quoted
    );
    assert_eq!(retire(&home, WHOLE), step(3, 0));
}
