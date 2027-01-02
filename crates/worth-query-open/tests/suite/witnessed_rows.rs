//! A clash is settled from three owners' parts and read by whoever may read
//! all three. To anyone else every door answers as if it never settled.

use worth_query_ops::{OpsSessionExt, ReadHeadOpsExt};
mod access_table;
mod asked;
mod authored;
mod coverage;
mod failures;
mod live_pages;
mod memos;
mod neighbours;
pub(super) mod pairs;
pub(super) mod paths;
mod plant;
mod release_vectors;
mod reports;
mod scoped_memos;
mod structural;
mod terminal;

use worth_query_decl::lowering::{SettledRef, WorthSettledRow};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, RebacPolicy, ScopeKey,
    SpatialBox, WorthAction, WorthBinaryValue, WorthEntity, WorthIndex, WorthPairProducer,
    WorthSettledRow,
};
use worth_query_host::SettledPage;
use worth_query_host::{
    BranchId, Draft, Error, Frame, GrantTarget, Home, InstalledAction, Pace, ReadHead, Session,
    MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{DisclosureFingerprint, LiveSettled, OpsDraftAdvancedExt};

use super::fixture::{config, entrant, grant, text, Seen, TextKey};
use authored::{Chunk, Chunks};

pub(super) const OWNERS: [ScopeKey; 3] = [scope(31), scope(32), scope(33)];
/// Two more places: one the reader may be granted and one it never is.
const APART: ScopeKey = scope(34);
const DENIED: ScopeKey = scope(35);

const fn scope(raw: u64) -> ScopeKey {
    ScopeKey::__from_raw_storage(raw)
}

/// Parts naming one spot touch there. A part held against the first of two
/// touching parts clashes with both.
#[derive(WorthEntity)]
#[worth(name = "yard.part", keyed = TextKey)]
pub struct Part {
    pub gap: u64,
    #[worth(weak_ref = "a contact leaves with either part")]
    pub spot: Option<EntityRef<Part>>,
    #[worth(weak_ref = "a clash leaves with any part")]
    pub against: Option<EntityRef<Part>>,
}

#[derive(WorthIndex)]
#[worth(name = "yard.spots", on = Part, ordered(spot))]
pub struct Spots;

#[derive(WorthIndex)]
#[worth(name = "yard.held", on = Part, ordered(against))]
pub struct HeldParts;

#[derive(WorthSettledRow)]
#[worth(name = "yard.contact", key(left, right), witnessed_by(left, right))]
pub struct Contact {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: u64,
}

#[derive(WorthIndex)]
#[worth(name = "yard.contacts", on = Contact, ordered(left))]
pub struct Contacts;

#[derive(WorthSettledRow)]
#[worth(name = "yard.clash", key(contact, part), witnessed_by(contact, part))]
pub struct Clash {
    pub contact: SettledRef<Contact>,
    pub part: EntityRef<Part>,
    pub gap: u64,
    pub area: SpatialBox<1>,
}

#[derive(WorthIndex)]
#[worth(name = "yard.clash_areas", on = Clash, spatial(part; area))]
pub struct ClashAreas;

#[derive(WorthPairProducer)]
#[worth(name = "yard.touch", left = Spots, right = Spots, row = Contact, reads(Part::GAP))]
pub struct Touch;

#[derive(WorthPairProducer)]
#[worth(
    name = "yard.meet", left = Contacts, right = HeldParts, row = Clash,
    reads(Contact::GAP, Part::GAP)
)]
pub struct Meet;

/// How many clashes the reader sees.
#[worth_query_decl::question(name = "yard.clash_count", question = reports::ClashesOf, publishes = Part::GAP, output = u64,)]
pub struct ClashCount;

/// How wide a clash is, roughly.
#[worth_query_decl::question(name = "yard.report", question = reports::Band, output = u64, uses(Report),)]
pub struct Report;

#[worth_query_decl::question(name = "yard.part_gap", question = EntityRef<Part>, output = u64,)]
pub struct PartGap;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "yard.op")]
#[repr(u8)]
pub enum YardOp {
    SeedParts = 1,
    InsertPart {
        scope: u64,
        gap: u64,
        spot: Option<EntityRef<Part>>,
        against: Option<EntityRef<Part>>,
    } = 2,
    InsertPartKeyed {
        scope: u64,
        key: worth_query_decl::BoundedString<64>,
        gap: u64,
        spot: Option<EntityRef<Part>>,
        against: Option<EntityRef<Part>>,
    } = 3,
    InsertPartsRange {
        scope: u64,
        count: u64,
    } = 4,
    InsertHiddenClashes {
        scope: u64,
        count: u64,
    } = 5,
    InsertKeyedAndMove {
        scope: u64,
        key: worth_query_decl::BoundedString<64>,
        move_to: u64,
    } = 6,
    SeedKeyedClash {
        second: EntityRef<Part>,
        third: EntityRef<Part>,
    } = 7,
    ReplaceAndMeet {
        first: EntityRef<Part>,
        old_second: EntityRef<Part>,
        right: EntityRef<Part>,
        new_scope: u64,
    } = 8,
    SetGap {
        part: EntityRef<Part>,
        gap: u64,
    } = 9,
    SetSpot {
        part: EntityRef<Part>,
        spot: Option<EntityRef<Part>>,
    } = 10,
    SetAgainst {
        part: EntityRef<Part>,
        against: Option<EntityRef<Part>>,
    } = 11,
    Meet {
        first: EntityRef<Part>,
        second: EntityRef<Part>,
        third: EntityRef<Part>,
    } = 12,
    PartFrom {
        part: EntityRef<Part>,
    } = 13,
    MoveScope {
        part: EntityRef<Part>,
        scope: u64,
    } = 14,
    DeletePart {
        part: EntityRef<Part>,
    } = 15,
    InsertWitnessedChunksRange {
        count: u64,
        witness: EntityId,
    } = 16,
    InsertWitnessedChunk {
        key: worth_query_decl::InlineBytes<64>,
        gap: u64,
        witnesses: Vec<EntityId>,
    } = 17,
    SetChunkGap {
        chunk: EntityRef<Chunk>,
        gap: u64,
    } = 18,
    DeleteChunk {
        chunk: EntityRef<Chunk>,
    } = 19,
    InsertWitnessedChunkWithBlob {
        key: worth_query_decl::InlineBytes<64>,
        gap: u64,
        witnesses: Vec<EntityId>,
        blob: worth_query_decl::InlineBytes<64>,
    } = 20,
    InsertUnwitnessedChunk {
        gap: u64,
    } = 21,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.yard_out",version=1,life=owner)]
pub struct YardOut {
    pub parts: worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
    pub triples: worth_query_decl::BoundedVec<Parts, 4096>,
    pub chunks: worth_query_decl::BoundedVec<EntityRef<Chunk>, 4096>,
}

fn apply_yard_ops<A>(d: &mut Draft<'_, Yard, A>, ops: Vec<YardOp>) -> Result<YardOut, Error>
where
    A: worth_query_decl::lowering::WorthAction
        + worth_query_decl::lowering::Writes<Part>
        + worth_query_decl::lowering::WritesField<
            Part,
            <Part as worth_query_decl::lowering::GroupField<{ Part::GAP.position() }>>::Marker,
        > + worth_query_decl::lowering::WritesField<
            Part,
            <Part as worth_query_decl::lowering::GroupField<{ Part::SPOT.position() }>>::Marker,
        > + worth_query_decl::lowering::WritesField<
            Part,
            <Part as worth_query_decl::lowering::GroupField<{ Part::AGAINST.position() }>>::Marker,
        > + worth_query_decl::lowering::Writes<Chunk>
        + worth_query_decl::lowering::WritesField<
            Chunk,
            <Chunk as worth_query_decl::lowering::GroupField<{ Chunk::GAP.position() }>>::Marker,
        > + worth_query_decl::lowering::WritesField<
            Chunk,
            <Chunk as worth_query_decl::lowering::GroupField<{ Chunk::DATA.position() }>>::Marker,
        >,
    Yard: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
{
    let mut out = YardOut::default();
    for op in ops {
        match op {
            YardOp::SeedParts => {
                for s in OWNERS {
                    out.parts.try_push(d.in_scope(s).insert(Part {
                        gap: 7,
                        spot: None,
                        against: None,
                    })?)?;
                }
            }
            YardOp::InsertPart {
                scope: s,
                gap,
                spot,
                against,
            } => {
                out.parts
                    .try_push(d.in_scope(scope(s)).insert(Part { gap, spot, against })?)?;
            }
            YardOp::InsertPartKeyed {
                scope: s,
                key,
                gap,
                spot,
                against,
            } => {
                out.parts.try_push(
                    d.in_scope(scope(s))
                        .insert_keyed(&TextKey(key), Part { gap, spot, against })?,
                )?;
            }
            YardOp::InsertPartsRange { scope: s, count } => {
                for gap in 0..count {
                    out.parts.try_push(d.in_scope(scope(s)).insert(Part {
                        gap,
                        spot: None,
                        against: None,
                    })?)?;
                }
            }
            YardOp::InsertHiddenClashes { scope: s, count } => {
                for gap in 0..count {
                    let a = d.in_scope(scope(s)).insert(Part {
                        gap,
                        spot: None,
                        against: None,
                    })?;
                    let b = d.in_scope(scope(s)).insert(Part {
                        gap,
                        spot: None,
                        against: None,
                    })?;
                    let c = d.in_scope(scope(s)).insert(Part {
                        gap,
                        spot: None,
                        against: None,
                    })?;
                    d.set(a, Part::SPOT, Some(a))?;
                    d.set(b, Part::SPOT, Some(a))?;
                    d.set(c, Part::AGAINST, Some(a.min(b)))?;
                    out.triples.try_push([a, b, c])?;
                }
            }
            YardOp::InsertKeyedAndMove {
                scope: s,
                key,
                move_to,
            } => {
                let hidden = d.in_scope(scope(s)).insert_keyed(
                    &TextKey(key),
                    Part {
                        gap: 7,
                        spot: None,
                        against: None,
                    },
                )?;
                d.move_scope(hidden, scope(move_to))?;
                out.parts.try_push(hidden)?;
            }
            YardOp::SeedKeyedClash { second, third } => {
                d.set(second, Part::SPOT, Some(second))?;
                let first = d.in_scope(OWNERS[0]).insert_keyed(
                    &TextKey(text("first")),
                    Part {
                        gap: 7,
                        spot: Some(second),
                        against: None,
                    },
                )?;
                d.set(third, Part::AGAINST, Some(first.min(second)))?;
                out.parts.try_push(first)?;
            }
            YardOp::ReplaceAndMeet {
                first,
                old_second,
                right,
                new_scope,
            } => {
                d.set(old_second, Part::SPOT, None)?;
                let replacement = d.in_scope(scope(new_scope)).insert(Part {
                    gap: 7,
                    spot: None,
                    against: None,
                })?;
                d.set(first, Part::SPOT, Some(first))?;
                d.set(replacement, Part::SPOT, Some(first))?;
                d.set(right, Part::AGAINST, Some(first.min(replacement)))?;
                out.parts.try_push(replacement)?;
            }
            YardOp::SetGap { part, gap } => d.set(part, Part::GAP, gap)?,
            YardOp::SetSpot { part, spot } => d.set(part, Part::SPOT, spot)?,
            YardOp::SetAgainst { part, against } => d.set(part, Part::AGAINST, against)?,
            YardOp::Meet {
                first,
                second,
                third,
            } => {
                d.set(first, Part::SPOT, Some(first))?;
                d.set(second, Part::SPOT, Some(first))?;
                d.set(third, Part::AGAINST, Some(first.min(second)))?;
            }
            YardOp::PartFrom { part } => d.set(part, Part::SPOT, None)?,
            YardOp::MoveScope { part, scope: s } => d.move_scope(part, scope(s))?,
            YardOp::DeletePart { part } => d.delete(part)?,
            YardOp::InsertWitnessedChunksRange { count, witness } => {
                for gap in 0..count {
                    out.chunks.try_push(d.insert_witnessed(
                        &gap.to_le_bytes(),
                        Chunk { gap, data: None },
                        &[witness],
                    )?)?;
                }
            }
            YardOp::InsertWitnessedChunk {
                key,
                gap,
                witnesses,
            } => {
                out.chunks.try_push(d.insert_witnessed(
                    key.as_bytes(),
                    Chunk { gap, data: None },
                    &witnesses,
                )?)?;
            }
            YardOp::SetChunkGap { chunk, gap } => d.set(chunk, Chunk::GAP, gap)?,
            YardOp::DeleteChunk { chunk } => d.delete(chunk)?,
            YardOp::InsertWitnessedChunkWithBlob {
                key,
                gap,
                witnesses,
                blob,
            } => {
                let row =
                    d.insert_witnessed(key.as_bytes(), Chunk { gap, data: None }, &witnesses)?;
                let ticket: worth_query_host::StagedBlobId = worth_value::decode_admitted(
                    blob.as_bytes(),
                    worth_value::DecodeBudget::STORED,
                )
                .unwrap();
                d.attach_blob(row, Chunk::DATA, ticket)?;
                out.chunks.try_push(row)?;
            }
            YardOp::InsertUnwitnessedChunk { gap } => {
                out.chunks.try_push(d.insert(Chunk { gap, data: None })?)?;
            }
        }
    }
    Ok(out)
}

#[derive(WorthAction)]
#[worth(name = "yard.edit", writes(Part, Chunk))]
pub struct Edit {
    pub ops: worth_query_decl::BoundedVec<YardOp, 4096>,
}

impl InstalledAction<Yard> for Edit {
    type Made = YardOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, Yard, Self>,
        input: Self,
        _resources: &(),
    ) -> Result<Self::Made, Self::Refusal> {
        apply_yard_ops(d, input.ops.as_slice().to_vec())
    }
}

#[derive(WorthAction)]
#[worth(name = "yard.edit_as", subject = subject, writes(Part, Chunk))]
pub struct EditAs {
    pub subject: EntityRef<Part>,
    pub ops: worth_query_decl::BoundedVec<YardOp, 4096>,
}

impl InstalledAction<Yard> for EditAs {
    type Made = YardOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, Yard, Self>,
        input: Self,
        _resources: &(),
    ) -> Result<Self::Made, Self::Refusal> {
        apply_yard_ops(d, input.ops.as_slice().to_vec())
    }
}

worth_program! {
    pub struct Yard;
    name: "yard.core",


    declare: [Touch, Meet, Spots, HeldParts, Contacts, ClashAreas, Part, Chunk, Contact, Clash, Edit, EditAs, Sign, Chunks, ClashCount, Report, PartGap],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Parts = [EntityRef<Part>; 3];

/// `twin` runs the same program and settles no clash.
fn open(disk: &RamDisk, twin: bool) -> Home<Yard> {
    let home = reports::Reports::default().install(settling(disk, twin));
    home.open().unwrap().0
}

/// The yard before any recipe is installed.
fn settling(disk: &RamDisk, twin: bool) -> worth_query_open::HomeBuilder<Yard> {
    worth_query_open::HomeBuilder::<Yard>::new(RamMedia::new(disk), config())
        .bind_pair_producer::<Touch>(
            |reads, left, right| {
                let gap = reads.read_field(left, Part::GAP)?;
                let gap = gap.max(reads.read_field(right, Part::GAP)?);
                Ok(Some(ContactOpen { gap }))
            },
            (),
        )
        .bind_pair_producer::<Meet>(
            move |reads, contact, part| {
                let gap = reads.read_field(contact, Contact::GAP)?;
                let gap = gap.max(reads.read_field(part, Part::GAP)?);
                let area = everywhere();
                Ok((!twin).then_some(ClashOpen { gap, area }))
            },
            (),
        )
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
    let out = edit_ops(&author, vec![YardOp::SeedParts]);
    let parts = [out.parts[0], out.parts[1], out.parts[2]];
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
    let [first, second, third] = world.parts;
    edit_ops(
        &world.author,
        vec![YardOp::Meet {
            first,
            second,
            third,
        }],
    );
    world
}

fn edit_ops(session: &Session<Yard>, ops: Vec<YardOp>) -> YardOut {
    session
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        })
        .unwrap()
}

fn meet_op([first, second, third]: Parts) -> YardOp {
    YardOp::Meet {
        first,
        second,
        third,
    }
}

fn part_from_op(part: EntityRef<Part>) -> YardOp {
    YardOp::PartFrom { part }
}

impl World {
    /// Moves part `at` to `scope`, which is nothing the reader is told.
    fn place(&self, at: usize, scope: ScopeKey) {
        let before = self.posture();
        edit_ops(
            &self.author,
            vec![YardOp::MoveScope {
                part: self.parts[at],
                scope: scope.get(),
            }],
        );
        assert_eq!(self.posture(), before, "no grant or relation moved");
    }

    fn posture(&self) -> DisclosureFingerprint {
        self.pin().disclosure_fingerprint().unwrap()
    }

    fn pin(&self) -> ReadHead<Yard> {
        self.reader.pin().unwrap()
    }

    /// What the reader is shown of the clash by its third part.
    fn clashes(&self, pin: &ReadHead<Yard>) -> Vec<(EntityId, u64)> {
        shown(
            pin.pairs::<Meet>(worth_query_host::PairQuery::Right(self.parts[2]))
                .unwrap(),
        )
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
fn anywhere(world: &World) -> (EntityRef<Part>, SpatialBox<1>) {
    (world.parts[2], everywhere())
}

fn shown(page: SettledPage<Clash>) -> Vec<(EntityId, u64)> {
    let rows = page.complete().unwrap().into_iter();
    rows.map(|row| (row.0.id(), row.1.decode().unwrap().gap))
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
                self.rows = rows.iter().map(|row| row.0).collect();
            }
            Frame::Delta(delta) => {
                assert!(delta.gaps.is_empty());
                let moved = |id: &SettledRef<Clash>| {
                    delta.removed.contains(id) || delta.changed.iter().any(|row| row.0 == *id)
                };
                self.rows.retain(|id| !moved(id));
                self.rows.extend(delta.changed.iter().map(|row| row.0));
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
#[worth(name = "yard.sign", subject = subject, writes(Part, Chunk), branch_quorum=APPROVAL)]
pub struct Sign {
    pub subject: EntityRef<Part>,
    pub ops: worth_query_decl::BoundedVec<YardOp, 4096>,
}

impl InstalledAction<Yard> for Sign {
    type Made = ();
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, Yard, Self>,
        input: Self,
        _resources: &(),
    ) -> Result<Self::Made, Self::Refusal> {
        apply_yard_ops(d, input.ops.as_slice().to_vec()).map(drop)
    }
}
