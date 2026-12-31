//! A clash is settled from three owners' parts and read by whoever may read
//! all three. To anyone else every door answers as if it never settled.

mod access_table;
mod asked;
mod authored;
mod coverage;
mod failures;
mod live_pages;
mod memos;
mod neighbours;
mod pairs;
pub(super) mod paths;
mod plant;
mod release_vectors;
mod reports;
mod scoped_memos;
mod terminal;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, IndexProbe, RebacPolicy,
    ScopeKey, SettledRef, SpatialBox, WorthAction, WorthManagedIndex, WorthMultikeyIndex,
    WorthPairProducer, WorthProducer, WorthSchema, WorthSettledRow,
};
use worth_query_host::{
    Acted, BranchId, DisclosureFingerprint, Draft, Error, Frame, GrantTarget, Home, LiveSettled,
    Pace, PinnedSnapshot, RamDisk, RamMedia, Run, Session, SettledPage, SnapshotRead, MAIN,
};

use super::fixture::{config, entrant, grant, Seen};
use authored::{Chunk, Chunks};

const OWNERS: [ScopeKey; 3] = [scope(31), scope(32), scope(33)];
/// Two more places: one the reader may be granted and one it never is.
const APART: ScopeKey = scope(34);
const DENIED: ScopeKey = scope(35);

const fn scope(raw: u64) -> ScopeKey {
    ScopeKey::__from_raw_storage(raw)
}

/// Parts naming one spot touch there. A part held against the first of two
/// touching parts clashes with both.
#[derive(WorthSchema)]
#[worth(entity = "yard.part")]
pub struct Part {
    pub gap: u64,
    #[worth(weak_ref = "a contact leaves with either part")]
    pub spot: Option<EntityRef<Part>>,
    #[worth(weak_ref = "a clash leaves with any part")]
    pub against: Option<EntityRef<Part>>,
}

#[derive(WorthManagedIndex)]
#[worth(index = "yard.spots", on = Part, ordered(spot))]
pub struct Spots;

#[derive(WorthManagedIndex)]
#[worth(index = "yard.held", on = Part, ordered(against))]
pub struct HeldParts;

#[derive(WorthSettledRow)]
#[worth(settled = "yard.contact", key(left, right), witnessed_by(left, right))]
pub struct Contact {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: u64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "yard.contacts", on = Contact, ordered(left))]
pub struct Contacts;

#[derive(WorthSettledRow)]
#[worth(
    settled = "yard.clash",
    key(contact, part),
    witnessed_by(contact, part)
)]
pub struct Clash {
    pub contact: SettledRef<Contact>,
    pub part: EntityRef<Part>,
    pub gap: u64,
    pub area: SpatialBox<1>,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "yard.clash_areas", on = Clash, spatial(part; area))]
pub struct ClashAreas;

#[derive(WorthPairProducer)]
#[worth(pairs = "yard.touch", left = Spots, right = Spots, row = Contact, reads(Part::GAP))]
pub struct Touch;

#[derive(WorthPairProducer)]
#[worth(
    pairs = "yard.meet", left = Contacts, right = HeldParts, row = Clash,
    reads(Contact::GAP, Part::GAP)
)]
pub struct Meet;

/// How many clashes the reader sees.
#[derive(WorthProducer)]
#[worth(producer = "yard.clash_count", evaluation = fresh, question = reports::ClashesOf, publishes = Part::GAP, output = u64, reads(Clash::CONTACT))]
pub struct ClashCount;

/// How wide a clash is, roughly.
#[derive(WorthProducer)]
#[worth(producer = "yard.report", evaluation = fresh, question = reports::Band, output = u64, reads(Clash::CONTACT, Clash::GAP), uses(Report))]
pub struct Report;

#[derive(WorthProducer)]
#[worth(producer = "yard.part_gap", evaluation = fresh, question = EntityRef<Part>, output = u64, reads(Part::GAP))]
pub struct PartGap;

#[derive(WorthAction)]
#[worth(action = "yard.edit", writes(Part, Chunk))]
pub struct Edit {}

worth_program! {
    pub struct Yard;
    name: "yard.core",
    entities: [Part, Chunk],
    indexes: [Spots, HeldParts, Contacts, ClashAreas],
    settled: [Contact, Clash],
    pair_producers: [Touch, Meet],
    actions: [Edit, Sign],
    queries: [Chunks],
    producers: [ClashCount, Report, PartGap],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Parts = [EntityRef<Part>; 3];

/// `twin` runs the same program and settles no clash.
fn open(disk: &RamDisk, twin: bool) -> Home<Yard> {
    let home = reports::Reports::default().install(settling(disk, twin));
    home.open().unwrap().0
}

/// The yard before any recipe is installed.
fn settling(disk: &RamDisk, twin: bool) -> worth_query_host::HomeBuilder<Yard> {
    Home::<Yard>::builder(RamMedia::new(disk), config())
        .produce_pairs::<Touch>(|reads, left, right| {
            let gap = reads.read_field(left, Part::GAP)?;
            let gap = gap.max(reads.read_field(right, Part::GAP)?);
            Ok(Some(ContactOpen { gap }))
        })
        .produce_pairs::<Meet>(move |reads, contact, part| {
            let gap = reads.read_field(contact, Contact::GAP)?;
            let gap = gap.max(reads.read_field(part, Part::GAP)?);
            let area = everywhere();
            Ok((!twin).then_some(ClashOpen { gap, area }))
        })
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
    enroll(open(disk, twin), readable)
}

fn enroll(home: Home<Yard>, readable: &[ScopeKey]) -> World {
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
                spot: None,
                against: None,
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
    mut write: impl FnMut(&mut Draft<'_, Yard, Edit>) -> Result<R, Error>,
) -> R {
    let acted = session.act(Run::fresh(session.principal(), Edit {}), |draft, _| {
        write(draft)
    });
    acted.and_then(Acted::executed).unwrap().0
}

fn meet(d: &mut Draft<'_, Yard, Edit>, [first, second, third]: Parts) -> Result<(), Error> {
    d.set(first, Part::SPOT, Some(first))?;
    d.set(second, Part::SPOT, Some(first))?;
    d.set(third, Part::AGAINST, Some(first.min(second)))
}

fn part_from(d: &mut Draft<'_, Yard, Edit>, part: EntityRef<Part>) -> Result<(), Error> {
    d.set(part, Part::SPOT, None)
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

    /// What the reader is shown of the clash by its third part.
    fn clashes(&self, pin: &PinnedSnapshot<Yard>) -> Vec<(EntityId, u64)> {
        shown(pin.pairs_of_right::<Meet>(self.parts[2]).unwrap())
    }

    /// The same page, kept live.
    fn page(&self) -> Page {
        let live = self
            .reader
            .live_settled::<ClashAreas>(anywhere(self), Pace::immediate());
        Page {
            live: live.unwrap(),
            rows: Vec::new(),
        }
    }
}

fn everywhere() -> SpatialBox<1> {
    SpatialBox::new([0.0], [1.0]).unwrap()
}

/// Every clash the third part of `world` could be in.
fn anywhere(world: &World) -> IndexProbe {
    IndexProbe::overlapping_in(world.parts[2], everywhere()).unwrap()
}

fn shown(page: SettledPage<Clash>) -> Vec<(EntityId, u64)> {
    let rows = page.complete().unwrap().into_iter();
    rows.map(|row| (row.id().id(), row.decode().unwrap().gap))
        .collect()
}

/// A live page of clashes and the rows its frames built.
struct Page {
    live: LiveSettled<Clash>,
    rows: Vec<SettledRef<Clash>>,
}

impl Page {
    fn poll(&mut self) -> Seen {
        match self.live.poll().unwrap() {
            Frame::Reset(page) => {
                let rows = page.complete().unwrap();
                self.rows = rows.iter().map(|row| row.id()).collect();
            }
            Frame::Delta(delta) => {
                assert!(delta.gaps.is_empty());
                let moved = |id: &SettledRef<Clash>| {
                    delta.removed.contains(id) || delta.changed.iter().any(|row| row.id() == *id)
                };
                self.rows.retain(|id| !moved(id));
                self.rows.extend(delta.changed.iter().map(|row| row.id()));
            }
            Frame::Pending { .. } => return Seen::Pending,
            Frame::Quiet => return Seen::Quiet,
        }
        Seen::Rows(self.rows.len())
    }
}

const APPROVAL: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "yard.sign", writes(Part, Chunk), branch_quorum=APPROVAL)]
pub struct Sign {}
