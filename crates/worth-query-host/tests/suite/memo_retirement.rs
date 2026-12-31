//! Storage maintenance forgets durable memo rows no reading can use again,
//! and the oldest past the budget. Every other memo stays warm, every
//! governed row and branch stays as it was, and a forgotten reading
//! computes the same answer again.

use std::sync::{Arc, Mutex};

use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Entity, EntityId, EntityRef, NoRefusal, Producer,
    Query, RebacPolicy, Uses, WorthAction, WorthBinaryValue, WorthProducer, WorthProgram,
    WorthProjection, WorthQuery, WorthQuestion, WorthRecipe, WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, Confined, Demanded, Error, Home, HomeBuilder, HomeConfig, Media, MemoBudget,
    MemoRetirement, MemoSweepLimits, PinnedSnapshot, RamDisk, RamMedia, RawBytes, Run, Session,
    SnapshotRead, MAIN,
};

use super::fixture::{answered, config, packed, principal, unpacked, OWNER};
use super::one_job::{AskOnce, SaveOnce};

mod blobs;
mod budget;
mod histories;
mod maintenance;
mod open_readers;
mod overlapping_steps;
mod stopped_children;

#[derive(Clone, Debug, PartialEq, WorthSchema)]
#[worth(entity = "press.plate")]
pub struct Plate {
    pub size: i64,
}

#[derive(WorthAction)]
#[worth(action = "press.cut", writes(Plate))]
pub struct Cut {}

#[derive(WorthQuery)]
#[worth(query = "press.sized", from = Plate, public, select(size))]
pub struct Sized {
    #[worth(on = size, cmp = "in")]
    pub sizes: Vec<i64>,
}

/// Long enough that every output spills to a blob.
type Sheet = RawBytes;

/// The sheet of a plate, or one of a given size that reads no plate.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "press.rendering")]
#[repr(u8)]
pub enum Rendering {
    Of(EntityRef<Plate>) = 1,
    Blank(i64) = 2,
}

impl WorthQuestion for Rendering {}

#[derive(WorthProducer)]
#[worth(producer = "press.render", evaluation = fresh, question = Rendering, output = Sheet, reads(Plate::SIZE))]
pub struct Render;

#[derive(WorthProducer)]
#[worth(producer = "press.render", version = 2, evaluation = fresh, question = Rendering, output = Sheet, reads(Plate::SIZE))]
pub struct RevisedRender;

#[derive(WorthProducer)]
#[worth(producer = "press.weigh", evaluation = fresh, question = EntityRef<Plate>, output = i64, reads(Plate::SIZE))]
pub struct Weigh;

/// What a quote adds up.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "press.quoting")]
#[repr(u8)]
pub enum Quoting {
    /// The measure of a sheet, and how many plates have a size below this.
    Sheet(Rendering, i64) = 1,
    /// The plates of size zero. The number tells equal questions apart.
    Like(u8) = 2,
    /// This number, read from nothing.
    Fixed(i64) = 3,
    /// What this packed quote is.
    Through(RawBytes) = 4,
}

impl WorthQuestion for Quoting {}

/// Measures the rendered sheet, so its memo depends on the render's.
#[derive(WorthProducer)]
#[worth(producer = "press.quote", evaluation = fresh, question = Quoting, output = i64, reads(Plate::SIZE), uses(Quote, Render))]
pub struct Quote;

#[derive(WorthProducer)]
#[worth(producer = "press.quote", evaluation = fresh, question = Quoting, output = i64, reads(Plate::SIZE), uses(RevisedQuote, RevisedRender))]
pub struct RevisedQuote;

/// The plates to total.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "press.plates")]
#[repr(u8)]
pub enum Plates {
    /// Every one from this size up to that, each read by itself.
    Sizes(i64, i64) = 1,
    /// Those in so many slots from this one's on, projected by the page.
    Slots(EntityRef<Plate>, u64) = 2,
}

/// The sizes of some plates, added up and shown as the size of another.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "press.totalling")]
pub struct Totalling {
    shown_on: EntityRef<Plate>,
    of: Plates,
}

impl WorthQuestion for Totalling {
    fn about(&self) -> Option<EntityId> {
        Some(self.shown_on.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "press.total", evaluation = fresh, question = Totalling, publishes = Plate::SIZE, output = i64, reads(Plate::SIZE))]
pub struct Total;

/// A sheet engraved from one plate and shown as the size of another.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "press.engraving")]
pub struct Engraving {
    shown_on: EntityRef<Plate>,
    from: EntityRef<Plate>,
    nth: u8,
}

impl WorthQuestion for Engraving {
    fn about(&self) -> Option<EntityId> {
        Some(self.shown_on.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "press.engrave", evaluation = fresh, question = Engraving, publishes = Plate::SIZE, output = Sheet, reads(Plate::SIZE))]
pub struct Engrave;

/// What a quote makes of a rendered sheet.
trait Measured {
    fn measure(&self) -> i64;
}

impl Measured for Sheet {
    fn measure(&self) -> i64 {
        self.as_bytes().len() as i64
    }
}

/// A program of the press, with the recipes it declares.
trait Floor: WorthProgram {
    fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self>;
}

macro_rules! press {
    ($program:ident, $version:literal, $render:ident, $quote:ident, $sheet:expr) => {
        worth_program! {
            pub struct $program;
            name: "press.floor", version: $version,
            entities: [Plate], actions: [Cut], queries: [Sized],
            producers: [$render, Weigh, $quote, Total, Engrave],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }

        impl Floor for $program {
            fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self> {
                let [renders, weighs, quotes] = [(); 3].map(|()| ran.clone());
                home.recipe::<$render>(move |c, asked| {
                    Ok($sheet(match asked {
                        Rendering::Of(plate) => renders.size(c, *plate)?,
                        Rendering::Blank(size) => *size,
                    })?)
                })
                .recipe::<Weigh>(move |c, plate| Ok(weighs.size(c, *plate)?))
                .recipe::<$quote>(move |c, asked| quote::<_, _, $render>(c, asked, &quotes))
                .recipe::<Total>(|c, asked| Ok(total(c, asked)?))
                .recipe::<Engrave>(|c, asked| {
                    let size = c.row(asked.from)?.size as u8;
                    let bytes = vec![size + asked.nth; 256 << 10];
                    Ok(RawBytes::try_new(bytes).map_err(Error::from)?)
                })
            }
        }
    };
}

press!(Press, 1, Render, Quote, blobs::sheet);
press!(NextPress, 2, Render, Quote, blobs::sheet);
press!(RevisedPress, 1, RevisedRender, RevisedQuote, |size| {
    blobs::sheet_of(size, blobs::BYTES + 1)
});
mod revisions;

fn quote<P, W, R>(
    c: &Confined<'_, P, W>,
    asked: &Quoting,
    ran: &Ran,
) -> Result<i64, Demanded<NoRefusal>>
where
    P: Declares<Entity, Plate> + Declares<Query, Sized>,
    P: Declares<Producer, W> + Declares<Producer, R>,
    W: WorthRecipe<Question = Quoting, Output = i64, Refusal = NoRefusal> + Uses<W> + Uses<R>,
    R: WorthRecipe<Question = Rendering, Refusal = NoRefusal, Output: Measured>,
{
    let like = |sizes| Ok::<_, Error>(c.query_all(Sized { sizes })?.len() as i64);
    Ok(match asked {
        Quoting::Sheet(sheet, below) => {
            let sheet = answered(c.ask::<R>(sheet)?).measure();
            match below {
                0 => sheet,
                below => sheet + like((0..*below).collect())?,
            }
        }
        Quoting::Like(key) => {
            ran.push((*key).into());
            like(vec![0])?
        }
        Quoting::Fixed(number) => *number,
        Quoting::Through(quote) => answered(c.ask::<W>(&unpacked(quote))?),
    })
}

#[derive(WorthProjection)]
#[worth(of = Plate)]
struct Size {
    size: i64,
}

fn total<P: Declares<Entity, Plate> + Declares<Query, Sized>>(
    c: &Confined<'_, P, Total>,
    asked: &Totalling,
) -> Result<i64, Error> {
    let mut total = 0;
    match &asked.of {
        Plates::Sizes(from, to) => {
            let sizes = (*from..*to).collect();
            for row in c.query_all(Sized { sizes })? {
                total += c.field(row.id()?, Plate::SIZE)?.present().unwrap();
            }
        }
        Plates::Slots(first, slots) => {
            let first = first.id();
            let at = |slot| EntityRef::new(EntityId::new(first.table(), first.slot() + slot, 0));
            let ids = (0..*slots).map(at).collect::<Result<Vec<Id>, _>>()?;
            for page in ids.chunks(4096) {
                let sizes = c.project_many::<Size>(page)?;
                total += sizes.iter().map(|(_, row)| row.size).sum::<i64>();
            }
        }
    }
    Ok(total)
}

type Id = EntityRef<Plate>;

/// Everything a step may examine in these tests.
const WHOLE: MemoSweepLimits = MemoSweepLimits::new(1024, 1024);

fn open<P: Floor>(disk: &RamDisk, config: HomeConfig) -> Home<P> {
    Ran::default().open(disk, config)
}

/// The home of `disk` closed and reopened with nothing of it in memory.
fn cold<P: WorthProgram, Q: Floor>(disk: &RamDisk, home: Home<P>) -> Home<Q> {
    Ran::default().cold(disk, home)
}

fn session<P: WorthProgram>(home: &Home<P>) -> Session<P> {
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

fn retire<P: worth_query_decl::WorthProgram>(
    home: &Home<P>,
    limits: MemoSweepLimits,
) -> MemoRetirement {
    home.retire_memos_within_budget(limits).unwrap()
}

fn step(rows_examined: usize, rows_retired: usize) -> MemoRetirement {
    MemoRetirement {
        rows_examined,
        rows_retired,
        more_remaining: false,
    }
}

/// Which plates' recipes ran, by size, in the homes opened with it.
#[derive(Clone, Default)]
struct Ran(Arc<Mutex<Vec<i64>>>);

impl Ran {
    fn open<P: Floor>(&self, disk: &RamDisk, config: HomeConfig) -> Home<P> {
        self.open_on(RamMedia::new(disk), config)
    }

    fn open_on<P: Floor>(&self, media: impl Media + 'static, config: HomeConfig) -> Home<P> {
        let config = config.storage(worth_query_host::StoragePolicy {
            max_commit_bytes: 64 << 20,
            ..Default::default()
        });
        let home = P::installed(Home::<P>::builder(media, config), self);
        home.open().unwrap().0
    }

    fn cold<P: WorthProgram, Q: Floor>(&self, disk: &RamDisk, home: Home<P>) -> Home<Q> {
        home.close().unwrap();
        drop(home);
        self.open(disk, config())
    }

    fn push(&self, size: i64) {
        self.0.lock().unwrap().push(size);
    }

    fn size<P: Declares<Entity, Plate>, W>(
        &self,
        reads: &Confined<'_, P, W>,
        plate: Id,
    ) -> Result<i64, Error> {
        let size = reads.row(plate)?.size;
        self.push(size);
        Ok(size)
    }

    /// The sizes whose recipes ran since the last call.
    fn take(&self) -> Vec<i64> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// Persists the weight of each plate of `pin`.
fn persist<P: Declares<Producer, Weigh>>(
    home: &Home<P>,
    pin: &PinnedSnapshot<P>,
    plates: &[Id],
) -> Vec<i64> {
    let weigh = |plate: &Id| home.save::<Weigh>(pin, *plate).unwrap();
    plates.iter().map(weigh).collect()
}

/// The weight of each plate as a plain read answers it, saving none.
fn weights<P: Declares<Producer, Weigh>>(pin: &PinnedSnapshot<P>, plates: &[Id]) -> Vec<i64> {
    let weigh = |plate: &Id| pin.once::<Weigh>(*plate).unwrap();
    plates.iter().map(weigh).collect()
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
    let home: Home<Press> = ran.open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 4);
    persist(&home, &presser.pin().unwrap(), &ids);
    drop(presser);

    let home: Home<NextPress> = ran.cold(&disk, home);
    let presser = session(&home);
    let head = presser.pin().unwrap().commit();
    ran.take();
    persist(&home, &presser.pin().unwrap(), &ids[..2]);
    assert_eq!(ran.take(), [0, 1], "another version's memos answer nothing");
    assert_eq!(retire(&home, WHOLE), step(6, 4));
    assert_eq!(retire(&home, WHOLE), step(2, 0));
    drop(presser);

    let home: Home<NextPress> = ran.cold(&disk, home);
    let presser = session(&home);
    let pin = presser.pin().unwrap();
    assert_eq!(retire(&home, WHOLE), step(2, 0), "retired rows stay gone");
    assert_eq!(weights(&pin, &ids), [0, 1, 2, 3]);
    assert_eq!(ran.take(), [2, 3]);
    assert_eq!(pin.commit(), head);
    assert_eq!(sizes(&presser, &ids), [0, 1, 2, 3]);
}
mod causes;
mod layout;
