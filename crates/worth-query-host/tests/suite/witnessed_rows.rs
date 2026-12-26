//! A clash is settled from three owners' parts and read by whoever may read
//! all three. To anyone else every door answers as if it never settled.

mod access_table;
mod authored;
mod live_pages;
mod memos;
mod paths;
mod release_vectors;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, BranchId, DisclosureFingerprint, Draft, EntityId, Error, GrantTarget, Home,
    PinnedSnapshot, RamDisk, RamMedia, Run, ScopeKey, Session, MAIN,
};

use super::fixture::{config, entrant, grant};
use authored::{Chunk, Chunks};

const OWNERS: [ScopeKey; 3] = [scope(31), scope(32), scope(33)];
/// Two more places: one the reader may be granted and one it never is.
const APART: ScopeKey = scope(34);
const DENIED: ScopeKey = scope(35);

const fn scope(raw: u64) -> ScopeKey {
    ScopeKey::__from_raw_storage(raw)
}

/// Its two partners are what it settles one clash with.
#[derive(WorthSchema)]
#[worth(entity = "yard.part")]
pub struct Part {
    pub gap: u64,
    #[worth(weak_ref = "a clash leaves with either part")]
    pub second: Option<EntityRef<Part>>,
    #[worth(weak_ref = "a clash leaves with either part")]
    pub third: Option<EntityRef<Part>>,
}

#[derive(WorthSchema)]
#[worth(entity = "yard.clash")]
pub struct Clash {
    pub gap: u64,
}

#[derive(WorthQuery)]
#[worth(query = "yard.clashes", from = Clash, public, order_by(gap))]
pub struct Clashes;

#[derive(WorthProducer)]
#[worth(producer = "yard.meet", evaluation = fresh, output = u64, reads(Part), required, emits(Clash))]
pub struct Meet;

/// How many clashes the reader sees.
#[derive(WorthProducer)]
#[worth(producer = "yard.clash_count", evaluation = fresh, output = u64, reads(Clash))]
pub struct ClashCount;

/// The count, asked of [`ClashCount`].
#[derive(WorthProducer)]
#[worth(producer = "yard.report", evaluation = fresh, output = u64, reads(Clash))]
pub struct Report;

#[derive(WorthAction)]
#[worth(action = "yard.edit", writes(Part, Chunk))]
pub struct Edit {}

worth_program! {
    pub struct Yard;
    name: "yard.core",
    entities: [Part, Clash, Chunk],
    actions: [Edit, Sign],
    producers: [Meet, ClashCount, Report],
    queries: [Clashes, Chunks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Parts = [EntityRef<Part>; 3];

/// `twin` runs the same program and settles nothing.
fn open(disk: &RamDisk, twin: bool) -> Home<Yard> {
    Home::<Yard>::builder(RamMedia::new(disk), config())
        .produce_witnessed_rows::<Meet, Part>(move |reads, part, rows| {
            let partners = (
                reads.field(part, Part::SECOND)?,
                reads.field(part, Part::THIRD)?,
            );
            if let (Some(second), Some(third)) = partners
                && !twin
            {
                let gap = reads.field(part, Part::GAP)?;
                rows.put(b"clash", Clash { gap }, [second.id(), third.id()])?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0
}

struct World {
    home: Home<Yard>,
    author: Session<Yard>,
    reader: Session<Yard>,
    parts: Parts,
}

/// One part of each owner, not yet meeting, and a reader of `readable`.
fn apart(twin: bool, readable: &[ScopeKey]) -> World {
    on(&RamDisk::new(), twin, readable)
}

fn on(disk: &RamDisk, twin: bool, readable: &[ScopeKey]) -> World {
    let home = open(disk, twin);
    let author = entrant(&home, "author");
    let writes = &[Ability::Read, Ability::Write];
    grant(
        &home,
        ("author on main", author),
        writes,
        GrantTarget::Branch(MAIN),
    );
    for scope in OWNERS.into_iter().chain([APART, DENIED]) {
        let label = format!("author in {}", scope.get());
        grant(&home, (&label, author), writes, GrantTarget::Scope(scope));
    }
    let reader = entrant(&home, "reader");
    for scope in readable {
        let label = format!("reader in {}", scope.get());
        grant(
            &home,
            (&label, reader),
            &[Ability::Read],
            GrantTarget::Scope(*scope),
        );
    }
    let (author, reader) = (home.session(author).unwrap(), home.session(reader).unwrap());
    let parts = edit(&author, |d| {
        let mut insert = |scope| {
            d.in_scope(scope).insert(Part {
                gap: 7,
                second: None,
                third: None,
            })
        };
        Ok([insert(OWNERS[0])?, insert(OWNERS[1])?, insert(OWNERS[2])?])
    });
    World {
        home,
        author,
        reader,
        parts,
    }
}

/// The same parts, settled into one clash.
fn world(twin: bool, readable: &[ScopeKey]) -> World {
    let world = apart(twin, readable);
    edit(&world.author, |d| meet(d, world.parts));
    world
}

fn edit<R>(
    session: &Session<Yard>,
    write: impl FnMut(&mut Draft<'_, Yard, Edit>) -> Result<R, Error>,
) -> R {
    let acted = session.act::<Edit, _>(Run::Fresh, session.principal(), None, write);
    acted.and_then(Acted::executed).unwrap().0
}

fn meet(d: &mut Draft<'_, Yard, Edit>, [first, second, third]: Parts) -> Result<(), Error> {
    d.set(first, Part::SECOND, Some(second))?;
    d.set(first, Part::THIRD, Some(third))
}

fn part_from(d: &mut Draft<'_, Yard, Edit>, part: EntityRef<Part>) -> Result<(), Error> {
    d.set(part, Part::SECOND, None)
}

impl World {
    /// Moves part `at` to `scope`, which is nothing the reader is told.
    fn place(&self, at: usize, scope: ScopeKey) {
        let before = self.posture();
        edit(&self.author, |d| d.move_scope(self.parts[at], scope));
        assert_eq!(self.posture(), before, "no grant or relation moved");
    }

    fn posture(&self) -> DisclosureFingerprint {
        self.pin().disclosure_fingerprint().unwrap()
    }

    fn pin(&self) -> PinnedSnapshot<Yard> {
        self.reader.pin().unwrap()
    }
}

fn clashes(pin: &PinnedSnapshot<Yard>) -> Vec<(EntityId, u64)> {
    let page = pin.query(Clashes).unwrap();
    let rows = page.rows().iter();
    rows.map(|row| (row.id().unwrap().id(), row.decode().unwrap().gap))
        .collect()
}

const APPROVAL: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "yard.sign", writes(Part, Chunk), quorum=APPROVAL)]
pub struct Sign {}
