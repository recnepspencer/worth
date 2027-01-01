//! Storage maintenance forgets durable memo rows no reading can use again,
//! and the oldest past the budget. Every other memo stays warm, every
//! governed row and branch stays as it was, and a forgotten reading
//! computes the same answer again.

use std::sync::{Arc, Mutex};
use worth_query_ops::OpsReadExt;

use worth_query_decl::lowering::{Declares, Entity, NoRefusal, Producer, Query, WorthRecipe};
use worth_query_decl::{
    lowering::Uses, worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthEntity, WorthProgram, WorthProjection, WorthQuery,
};
use worth_query_host::{
    BranchId, Confined, Demanded, Error, Home, PinnedSnapshot, RawBytes, Session, SnapshotRead,
    MAIN,
};
use worth_query_open::{HomeBuilder, HomeConfig, Media, MemoBudget, RamDisk, RamMedia};
use worth_query_ops::{MemoRetirement, MemoSweepLimits};

use super::fixture::{answered, config, packed, principal, unpacked, OWNER};
use super::one_job::{AskOnce, SaveOnce};

mod blobs;
mod budget;
mod histories;
mod maintenance;
mod open_readers;
mod overlapping_steps;
mod stopped_children;

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "press.plate")]
pub struct Plate {
    pub size: i64,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "press.cut_op")]
#[repr(u8)]
pub enum CutOp {
    Insert { size: i64 } = 1,
    InsertRange { count: i64 } = 2,
    SetSize { plate: Id, size: i64 } = 3,
}

#[derive(WorthAction)]
#[worth(name = "press.cut", writes(Plate))]
pub struct Cut {
    pub op: CutOp,
}

impl<P: worth_query_decl::lowering::ProgramScope + Declares<Entity, Plate>>
    worth_query_host::InstalledAction<P> for Cut
{
    type Made = worth_query_decl::BoundedVec<Id, 65536>;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Error> {
        let rows = (|| -> Result<Vec<Id>, Error> {
            match input.op {
                CutOp::Insert { size } => Ok(vec![d.insert(Plate { size })?]),
                CutOp::InsertRange { count } => {
                    (0..count).map(|size| d.insert(Plate { size })).collect()
                }
                CutOp::SetSize { plate, size } => {
                    d.set(plate, Plate::SIZE, size)?;
                    Ok(Vec::new())
                }
            }
        })()?;
        Ok(worth_query_decl::BoundedVec::new(rows)?)
    }
}

#[derive(WorthQuery)]
#[worth(name = "press.sized", from = Plate, public, select(size))]
pub struct Sized {
    #[worth(on = size, cmp = "in")]
    pub sizes: Vec<i64>,
}

/// Long enough that every output spills to a blob.
type Sheet = RawBytes;

/// The sheet of a plate, or one of a given size that reads no plate.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "press.rendering")]
#[repr(u8)]
pub enum Rendering {
    Of(EntityRef<Plate>) = 1,
    Blank(i64) = 2,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.render", question = Rendering, output = Sheet, reads(Plate::SIZE), memo = none)]
pub struct Render;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.render", version = 2, question = Rendering, output = Sheet, reads(Plate::SIZE), memo = none)]
pub struct RevisedRender;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.weigh", question = EntityRef<Plate>, output = i64, reads(Plate::SIZE), memo = none)]
pub struct Weigh;

/// What a quote adds up.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "press.quoting")]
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

/// Measures the rendered sheet, so its memo depends on the render's.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.quote", question = Quoting, output = i64, reads(Plate::SIZE), uses(Quote, Render))]
pub struct Quote;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.quote", question = Quoting, output = i64, reads(Plate::SIZE), uses(RevisedQuote, RevisedRender))]
pub struct RevisedQuote;

/// The plates to total.
#[derive(Clone, WorthBinaryValue)]
#[worth(name = "press.plates")]
#[repr(u8)]
pub enum Plates {
    /// Every one from this size up to that, each read by itself.
    Sizes(i64, i64) = 1,
    /// Those in so many slots from this one's on, projected by the page.
    Slots(EntityRef<Plate>, u64) = 2,
}

/// The sizes of some plates, added up and shown as the size of another.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown_on, name = "press.totalling")]
pub struct Totalling {
    shown_on: EntityRef<Plate>,
    of: Plates,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.total", question = Totalling, publishes = Plate::SIZE, output = i64, reads(Plate::SIZE))]
pub struct Total;

/// A sheet engraved from one plate and shown as the size of another.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown_on, name = "press.engraving")]
pub struct Engraving {
    shown_on: EntityRef<Plate>,
    from: EntityRef<Plate>,
    nth: u8,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "press.engrave", question = Engraving, publishes = Plate::SIZE, output = Sheet, reads(Plate::SIZE), memo = none)]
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


        declare: [Plate, Cut, Sized, $render, $quote, Weigh, Total, Engrave],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
            }

        impl Floor for $program {
            fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self> {
                let [renders, weighs, quotes] = [(); 3].map(|()| ran.clone());
                home.bind_recipe::<$render>(move |c, asked| {
                    Ok($sheet(match asked {
                        Rendering::Of(plate) => renders.size(c, *plate)?,
                        Rendering::Blank(size) => *size,
                    })?)
                })
                .bind_recipe::<Weigh>(move |c, plate| Ok(weighs.size(c, *plate)?))
                .bind_recipe::<$quote>(move |c, asked| quote::<_, _, $render>(c, asked, &quotes))
                .bind_recipe::<Total>(|c, asked| Ok(total(c, asked)?))
                .bind_recipe::<Engrave>(|c, asked| {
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
    P: worth_query_decl::lowering::ProgramScope
        + Declares<Entity, Plate>
        + Declares<Query, Sized>
        + Declares<Producer, W>
        + Declares<Producer, R>,
    W: WorthRecipe<Question = Quoting, Output = i64, Refusal = NoRefusal> + Uses<W> + Uses<R>,
    R: WorthRecipe<Question = Rendering, Refusal = NoRefusal, Output: Measured>,
{
    let like = |sizes| {
        Ok::<_, Error>(
            c.query_with(Sized { sizes }, worth_query_host::QueryOptions::All)?
                .into_rows()
                .len() as i64,
        )
    };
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
            for row in c
                .query_with(Sized { sizes }, worth_query_host::QueryOptions::All)?
                .into_rows()
            {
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

fn open<P: Floor>(disk: &RamDisk, config: HomeConfig) -> Home<P>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    Ran::default().open(disk, config)
}

/// The home of `disk` closed and reopened with nothing of it in memory.
fn cold<P: WorthProgram, Q: Floor>(disk: &RamDisk, home: Home<P>) -> Home<Q>
where
    Q::Parts: worth_query_open::InstallParts<Q>,
{
    Ran::default().cold(disk, home)
}

fn session<P: WorthProgram>(home: &Home<P>) -> Session<P> {
    home.session(principal(home, "presser", OWNER)).unwrap()
}

fn cut<P>(session: &Session<P>, branch: BranchId, op: CutOp) -> Vec<Id>
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Action, Cut>
        + Declares<Entity, Plate>,
{
    session.branches().switch(branch).unwrap();
    let done = session.act(Cut { op });
    session.branches().switch(MAIN).unwrap();
    done.unwrap().into_iter().collect()
}

fn plates<P>(session: &Session<P>, count: i64) -> Vec<Id>
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Action, Cut>
        + Declares<Entity, Plate>,
{
    cut(session, MAIN, CutOp::InsertRange { count })
}

fn retire<P: worth_query_decl::WorthProgram>(
    home: &Home<P>,
    limits: MemoSweepLimits,
) -> MemoRetirement {
    worth_query_ops::OpsHome::new(home)
        .retire_memos_within_budget(limits)
        .unwrap()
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
    fn open<P: Floor>(&self, disk: &RamDisk, config: HomeConfig) -> Home<P>
    where
        P::Parts: worth_query_open::InstallParts<P>,
    {
        self.open_on(RamMedia::new(disk), config)
    }

    fn open_on<P: Floor>(&self, media: impl Media + 'static, config: HomeConfig) -> Home<P>
    where
        P::Parts: worth_query_open::InstallParts<P>,
    {
        let config = config.storage(worth_query_open::StoragePolicy {
            max_commit_bytes: 64 << 20,
            ..Default::default()
        });
        let home = P::installed(worth_query_open::HomeBuilder::<P>::new(media, config), self);
        home.open().unwrap().0
    }

    fn cold<P: WorthProgram, Q: Floor>(&self, disk: &RamDisk, home: Home<P>) -> Home<Q>
    where
        Q::Parts: worth_query_open::InstallParts<Q>,
    {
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
fn persist<P: worth_query_decl::lowering::ProgramScope + Declares<Producer, Weigh>>(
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
fn sizes<P: worth_query_decl::lowering::ProgramScope + Declares<Entity, Plate>>(
    session: &Session<P>,
    plates: &[Id],
) -> Vec<i64> {
    let pin = session.pin().unwrap();
    plates.iter().map(|id| pin.row(*id).unwrap().size).collect()
}

const NONE: [i64; 0] = [];

mod causes;
mod layout;
mod supersession;
