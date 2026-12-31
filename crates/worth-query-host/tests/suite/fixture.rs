//! A small CAD program and the homes, principals and grants the suites
//! share. Every suite opens its own home; nothing is shared across tests.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, ChangedKey, Counter, EntityRef,
    InvariantScope, ProducerRefusal, Reads, RebacPolicy, Scope, ScopeRows, SecretField, SpatialBox,
    Violation, WorthAction, WorthBinaryValue, WorthBranch, WorthInvariant, WorthManagedIndex,
    WorthMultikeyIndex, WorthQuery, WorthRecord, WorthSchema, Writes, WritesField,
};
use worth_query_host::{
    AuthChallengePolicy, AuthenticatedEvent, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator,
    GrantTarget, Home, HomeConfig, HomeId, ManualClock, Media, RamDisk, RamMedia, ScopeKey,
    Session, Timestamp,
};

mod counting;
pub(crate) mod datums;
pub(crate) mod directory;
mod drive;
mod grants;
mod interlude;
mod live;
mod memo;
pub(crate) mod org;
mod parked_reads;
mod plan;
mod refused_reads;
pub(crate) mod shop;

pub use counting::{
    answered, audit_parts, cad, count_parts, counting_home, packed, screened, unpacked, Count,
    Counting, PartAudit, PartCount, Screening,
};
pub use drive::{
    drive_home, relay_size, seen_size, sized, Doc, Docs, Drive, DriveEdit, FiledIn, Folder,
    RelayedSize, SeenSize,
};
pub use grants::{
    entrant, grant, principal, rights_on, seeded, EDITED_ELSEWHERE, EDITOR, OWNER, VIEWER,
};
pub use interlude::Interlude;
pub use live::{Held, Seen};
pub use memo::{observed, Memo};
pub use parked_reads::{FailingReads, ParkedReads};
pub use plan::{
    edit, plan_home, planner, refused_by, task, Affects, BlockedBy, ChangeOrder, Mentions, Note,
    Part as PlanPart, Plan, PlanEdit, Task, GATED,
};
pub use refused_reads::RefusedReads;

#[derive(WorthSchema)]
#[worth(entity = "cad.part", one_of(stage = [Drafted, Released]))]
pub struct Part {
    pub name: BoundedString<64>,
    pub x: i64,
    pub y: i64,
    #[worth(sensitive)]
    pub cost: i64,
    pub notes: BoundedString<256>,
    pub revisions: Counter,
}

#[derive(WorthSchema)]
#[worth(entity = "cad.hole", owned_by = Part, key = slot)]
pub struct Hole {
    pub slot: u16,
    pub depth: i64,
}

/// A stored drawing; vault rows reference its bytes as a blob.
#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "cad.drawing")]
pub struct Drawing {
    pub strokes: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "cad.vault")]
pub struct Vault {
    pub label: BoundedString<32>,
    pub pin: Option<SecretField<BoundedString<32>>>,
    #[worth(sensitive)]
    pub drawing: Option<BlobField<Drawing>>,
}

/// A placed region: its sensitive footprint and its tags.
#[derive(WorthSchema)]
#[worth(entity = "cad.region")]
pub struct Region {
    pub name: BoundedString<32>,
    #[worth(sensitive)]
    pub area: SpatialBox<2>,
    pub tags: BTreeSet<BoundedString<16>>,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "cad.regions_by_area", on = Region, spatial(area))]
pub struct RegionsByArea;

#[derive(WorthMultikeyIndex)]
#[worth(index = "cad.regions_by_tag", on = Region, each(tags))]
pub struct RegionsByTag;

/// A part's stage: drafted or released, never both.
#[derive(WorthRecord)]
#[worth(record = "cad.part.drafted", aspect_of = Part)]
pub struct Drafted {
    pub by: BoundedString<16>,
}

#[derive(WorthRecord)]
#[worth(record = "cad.part.released", aspect_of = Part)]
pub struct Released {
    #[worth(sensitive)]
    pub lot: i64,
}

/// A unit of measure every branch shares.
#[derive(WorthRecord)]
#[worth(record = "cad.unit", key(code))]
pub struct Unit {
    pub code: BoundedString<8>,
    pub per_metre: i64,
    #[worth(sensitive)]
    pub supplier: Option<BoundedString<16>>,
}

/// A supplier every branch shares; an order keeps it alive.
#[derive(WorthSchema)]
#[worth(entity = "cad.supplier", scope = home)]
pub struct Supplier {
    pub name: BoundedString<32>,
}

#[derive(WorthSchema)]
#[worth(entity = "cad.order")]
pub struct Order {
    #[worth(weak_ref = "supplier of record on the order")]
    pub supplier: EntityRef<Supplier>,
}

/// A mount point that exists only while some part holds it.
#[derive(WorthSchema)]
#[worth(entity = "cad.mount")]
pub struct Mount {
    pub label: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(relation = "cad.holds", from = Part, to = Mount, min_reachability = 1)]
pub struct Holds;

#[derive(WorthSchema)]
#[worth(relation = "cad.attached", from = Part, to = Part, acyclic, no_self_edge)]
pub struct Attached;

#[derive(WorthQuery)]
#[worth(query = "cad.parts_at_x", from = Part, ability = Read, order_by(y), limit = 2)]
pub struct PartsAtX {
    pub x: i64,
}

#[derive(WorthQuery)]
#[worth(query = "cad.parts_by_name", from = Part, public, order_by(name), limit = 2)]
pub struct PartsByName;

#[derive(WorthQuery)]
#[worth(query = "cad.costly", from = Part, ability = ReadSensitive, order_by(name))]
pub struct Costly {
    #[worth(on = cost, cmp = ">=")]
    pub at_least: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "cad.parts_by_x", on = Part, ordered(x))]
pub struct ByX;

#[derive(WorthMultikeyIndex)]
#[worth(index = "cad.part_notes", on = Part, bm25(notes))]
pub struct PartNotes;

/// The holes of one part are at most 100 deep in total.
pub struct DrillBudget;

impl WorthInvariant for DrillBudget {
    const NAME: &'static str = "cad.drill_budget";
    type Entity = Hole;

    fn prepare_scope(changed: ChangedKey<'_, Hole>) -> Scope<Hole> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Hole>, rows: ScopeRows<'_, Hole>) -> Result<(), Violation> {
        let mut depth = 0;
        for row in rows.iter() {
            depth += row.get(Hole::DEPTH)?;
        }
        match depth <= 100 {
            true => Ok(()),
            false => Err(Violation::new(format!("holes are {depth} deep in total"))),
        }
    }
}

/// At most two vaults share one disclosure scope, and each row a
/// partition check reads lies in that partition.
pub struct TwoVaultsPerScope;

impl WorthInvariant for TwoVaultsPerScope {
    const NAME: &'static str = "cad.two_vaults_per_scope";
    type Entity = Vault;

    fn prepare_scope(changed: ChangedKey<'_, Vault>) -> Scope<Vault> {
        Scope::partition(changed.scope_key())
    }

    fn check(scope: &Scope<Vault>, rows: ScopeRows<'_, Vault>) -> Result<(), Violation> {
        let mut count = 0;
        for row in rows.iter() {
            if scope.select() != InvariantScope::Partition(row.scope_key()) {
                return Err(Violation::new("a partition read a row of another scope"));
            }
            count += 1;
        }
        match count <= 2 {
            true => Ok(()),
            false => Err(Violation::new(format!("{count} vaults share one scope"))),
        }
    }
}

/// At most three vaults in the whole table.
pub struct VaultCeiling;

impl WorthInvariant for VaultCeiling {
    const NAME: &'static str = "cad.vault_ceiling";
    type Entity = Vault;

    fn prepare_scope(_: ChangedKey<'_, Vault>) -> Scope<Vault> {
        Scope::table()
    }

    fn check(_: &Scope<Vault>, rows: ScopeRows<'_, Vault>) -> Result<(), Violation> {
        let count = rows.iter().count();
        match count <= 3 {
            true => Ok(()),
            false => Err(Violation::new(format!("{count} vaults in all"))),
        }
    }
}

/// Retags a region: a pure action, so a gesture may run it.
#[derive(WorthAction)]
#[worth(action = "cad.retag", writes(Region))]
pub struct Retag {
    pub region: EntityRef<Region>,
}

/// Bills a part: an external effect behind a single-use step-up.
#[derive(WorthAction)]
#[worth(action = "cad.invoice", writes(Part), effect = external,
        fresh_auth(max_age_secs = 60, single_use))]
pub struct Invoice {
    pub part: EntityRef<Part>,
}

/// Edits any row of the program: what a session runs when the test is
/// about the rows it writes rather than the action writing them.
#[derive(WorthAction)]
#[worth(
    action = "cad.edit",
    writes(
        Part, Hole, Vault, Region, Mount, Supplier, Order, Drafted, Released, Unit, Attached, Holds
    )
)]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(action = "cad.apply_batch", writes(Part), basis = reviewed)]
pub struct ApplyBatch {}

/// Retags a region, with a hand-written bound past its declaration: a
/// write the derive would never have admitted compiles, and the run-time
/// confinement behind the bound refuses it.
#[derive(WorthAction)]
#[worth(action = "cad.stray", writes(Region))]
pub struct Stray {}

impl Reads<Part> for Stray {}
impl Writes<Part> for Stray {}
impl<const F: u16> WritesField<Part, F> for Stray {}
impl Reads<Supplier> for Stray {}
impl Writes<Supplier> for Stray {}

/// The refusal of every test producer that may decline its question.
#[derive(Clone, Debug, PartialEq, ProducerRefusal)]
#[worth(namespace = "suite.turned_down")]
pub enum TurnedDown {
    #[worth(say = "turned down for reason {code}")]
    Because { code: u32 },
}

/// Release branches take no direct write and are never deleted.
#[derive(WorthBranch)]
#[worth(prefix = "release/", forbid_direct_writes, forbid_delete)]
pub struct Release;

worth_program! {
    pub struct Cad;
    name: "cad.core",
    version: 1,
    entities: [Part, Hole, Vault, Region, Mount, Supplier, Order],
    records: [Drafted, Released, Unit],
    relations: [Attached, Holds],
    queries: [PartsAtX, PartsByName, Costly],
    indexes: [ByX, PartNotes, RegionsByArea, RegionsByTag],
    rules: [DrillBudget, TwoVaultsPerScope, VaultCeiling],
    actions: [Edit, ApplyBatch, Retag, Stray, Invoice],
    producers: [PartCount, PartAudit, Screening],
    branches: [Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub const SCOPE: ScopeKey = ScopeKey::DEFAULT;
pub const HOME: HomeId = HomeId::from_bytes([42; 16]);

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

/// Identical entropy for simulations comparing independently built Homes.
pub fn paired_key() -> worth_store::BirthKey {
    worth_store::BirthKey::new([19; 32]).unwrap()
}

/// The cad home's configuration: its declared step-up action bound to
/// [`issuer`], as a home must be to open.
pub fn config() -> HomeConfig {
    config_at(clock())
}

/// [`config`] reading time from `clock`.
pub fn config_at(clock: Arc<dyn worth_query_host::Clock>) -> HomeConfig {
    HomeConfig::new(HOME, clock, worth_query_host::CursorKey::new([7; 32]))
        .birth_key(paired_key())
        .action_issuer::<Invoice, _>(issuer())
}

/// A budget of `work_units` work units and `charged_bytes` charged bytes.
pub fn budget(work_units: u64, charged_bytes: u64) -> worth_query_host::ExecutionBudget {
    let ceiling = |ceiling| std::num::NonZeroU64::new(ceiling).expect("a positive ceiling");
    worth_query_host::ExecutionBudget::bounded(ceiling(work_units), ceiling(charged_bytes))
}

pub fn open_on(media: impl Media + 'static, config: HomeConfig) -> Home<Cad> {
    cad(Home::<Cad>::builder(media, config))
        .open()
        .expect("the cad home opens")
        .0
}

pub fn ram_home() -> Home<Cad> {
    open_on(RamMedia::new(&RamDisk::new()), config())
}

pub fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).expect("bounded text")
}

pub fn part(name: &str, x: i64, y: i64) -> Part {
    Part {
        name: text(name),
        x,
        y,
        cost: x * 10,
        notes: text(&format!("{name} bracket steel")),
        revisions: Counter::new(0),
    }
}

/// An editor's session on a fresh RAM home.
pub fn editor_home() -> (Home<Cad>, Session<Cad>) {
    let home = ram_home();
    let editor = principal(&home, "editor", EDITOR);
    for scope in EDITED_ELSEWHERE {
        let label = format!("editor@{}", scope.get());
        grant(&home, (&label, editor), EDITOR, GrantTarget::Scope(scope));
    }
    let session = home.session(editor).expect("a session opens");
    (home, session)
}

/// Codes that authenticate any request, observed at the fixture's instant.
pub struct Codes;

impl FreshAuthenticator for Codes {
    type Credential = u64;

    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *nonce,
            Timestamp::from_unix_micros(1_000_000),
        ))
    }
}

pub fn issuer() -> &'static FreshAuthIssuer<Codes> {
    static ISSUER: OnceLock<FreshAuthIssuer<Codes>> = OnceLock::new();
    ISSUER.get_or_init(|| FreshAuthIssuer::new(Codes))
}

/// A home whose reveals and protected actions need a fresh, single-use
/// proof from [`issuer`].
pub fn guarded_home() -> Home<Cad> {
    let policy = AuthChallengePolicy::new(60_000_000)
        .trusting(issuer())
        .single_use();
    open_on(RamMedia::new(&RamDisk::new()), config().fresh_auth(policy))
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key="fixture.ordinal",version=1,life=owner)]
pub struct Ordinal(pub i64);
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(key="fixture.plankey",version=1,life=owner)]
pub struct PlanKey {
    pub group: u64,
    pub index: u64,
}

impl PlanKey {
    pub fn number(index: u64) -> Self {
        Self { group: 0, index }
    }
    /// Test plans use short, case-sensitive identifiers. Assign an ordinal
    /// to each word of the grammar, including its length.
    pub fn word(word: &str) -> Self {
        let ordinal = word.chars().fold(1u128, |prefix, c| {
            assert!(c.is_ascii_graphic());
            prefix
                .checked_mul(96)
                .unwrap()
                .checked_add(u128::from(u32::from(c) - 32))
                .unwrap()
        });
        Self {
            group: u64::try_from(ordinal >> 64).unwrap() + 1,
            index: u64::try_from(ordinal & u128::from(u64::MAX)).unwrap(),
        }
    }
}
