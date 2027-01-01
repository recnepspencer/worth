//! A small CAD program and the homes, principals and grants the suites
//! share. Every suite opens its own home; nothing is shared across tests.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use worth_query_decl::lowering::{ChangedKey, InvariantScope, WorthInvariant};
use worth_query_decl::AuthChallengePolicy;
use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, Counter, EntityRef,
    ProducerRefusal, RebacPolicy, Scope, ScopeKey, ScopeRows, SecretField, SpatialBox, Timestamp,
    Violation, WorthBinaryValue, WorthBranch, WorthEntity, WorthIndex, WorthRecord, WorthRelation,
};
use worth_query_host::{GrantTarget, Home, HomeId, Session};
use worth_query_open::{
    AuthenticatedEvent, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator, HomeConfig,
    ManualClock, Media, RamDisk, RamMedia,
};

mod cad_actions;
mod counting;
mod credentials;
pub(crate) mod datums;
pub(crate) mod directory;
mod drive;
mod grants;
mod interlude;
mod keys;
mod live;
mod memo;
pub(crate) mod org;
mod parked_reads;
mod plan;
mod refused_reads;
pub(crate) mod shop;

pub use cad_actions::{
    ApplyBatch, AttachVaultBlob, CadHomeOp, CadHooks, CadOp, CadOps, CadResult, DeletePart,
    EditCad, FilePart, Filing, InsertPart, InsertPartKeyed, InsertVaultSecret, Invoice,
    LapseAttach, LapseReadRow, MigratePart, OrderedKeyedParts, QueryPartsAtX, Retag, RunHomeOp,
    SetPartCost, SetPartX, SetPartXTransition, SetPartY, SetVaultDrawing, SetVaultPin,
    StandingCheck, StandingOp, Stray, StrayOp,
};
pub use counting::{
    answered, audit_parts, cad, cad_with_hooks, count_parts, counting_home, packed, screened,
    unpacked, Count, Counting, PartAudit, PartCount, Screening,
};
pub use credentials::{guarded_home, issuer};
pub use drive::{
    drive_home, relay_size, seen_size, sized, Doc, Docs, Drive, DriveEdit, DriveOp, DriveOps,
    FiledIn, Folder, InsertDoc, RefileDoc, RelayedSize, SeedDrive, SeenSize, SetDocSize,
};
pub use grants::{
    entrant, grant, principal, rights_on, seeded, EDITED_ELSEWHERE, EDITOR, OWNER, VIEWER,
};
pub use interlude::Interlude;
pub use keys::{Ordinal, PlanKey, TextKey};
pub use live::{Held, Seen};
pub use memo::{observed, Memo};
pub use parked_reads::{FailingReads, ParkedReads};
pub use plan::{
    edit, plan_home, plan_home_with, planner, refused_by, Part as PlanPart, Plan, PlanEdit, PlanOp,
    PlanOps, PlanRace, PlanResult, Task, GATED,
};
pub use refused_reads::RefusedReads;

#[derive(WorthEntity)]
#[worth(name = "cad.part", keyed = TextKey, one_of(stage = [Drafted, Released]))]
pub struct Part {
    pub name: BoundedString<64>,
    pub x: i64,
    pub y: i64,
    #[worth(sensitive)]
    pub cost: i64,
    pub notes: BoundedString<256>,
    pub revisions: Counter,
}

#[derive(WorthEntity)]
#[worth(name = "cad.hole", owned_by = Part, key = slot)]
pub struct Hole {
    pub slot: u16,
    pub depth: i64,
}

/// A stored drawing; vault rows reference its bytes as a blob.
#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "cad.drawing")]
pub struct Drawing {
    pub strokes: u32,
}

#[derive(WorthEntity)]
#[worth(name = "cad.vault")]
pub struct Vault {
    pub label: BoundedString<32>,
    pub pin: Option<SecretField<BoundedString<32>>>,
    #[worth(sensitive)]
    pub drawing: Option<BlobField<Drawing>>,
}

/// A placed region: its sensitive footprint and its tags.
#[derive(WorthEntity)]
#[worth(name = "cad.region", keyed = TextKey)]
pub struct Region {
    pub name: BoundedString<32>,
    #[worth(sensitive)]
    pub area: SpatialBox<2>,
    pub tags: BTreeSet<BoundedString<16>>,
}

#[derive(WorthIndex)]
#[worth(name = "cad.regions_by_area", on = Region, spatial(area))]
pub struct RegionsByArea;

#[derive(WorthIndex)]
#[worth(name = "cad.regions_by_tag", on = Region, each(tags))]
pub struct RegionsByTag;

/// A part's stage: drafted or released, never both.
#[derive(WorthRecord)]
#[worth(name = "cad.part.drafted", aspect_of = Part)]
pub struct Drafted {
    pub by: BoundedString<16>,
}

#[derive(WorthRecord)]
#[worth(name = "cad.part.released", aspect_of = Part)]
pub struct Released {
    #[worth(sensitive)]
    pub lot: i64,
}

/// A unit of measure every branch shares.
#[derive(WorthRecord)]
#[worth(name = "cad.unit", key(code))]
pub struct Unit {
    pub code: BoundedString<8>,
    pub per_metre: i64,
    #[worth(sensitive)]
    pub supplier: Option<BoundedString<16>>,
}

/// A governance-only unit record for governance atomicity tests.
#[derive(WorthRecord)]
#[worth(name = "cad.gov_unit", key(code), governed)]
pub struct GovUnit {
    pub code: BoundedString<8>,
    pub per_metre: i64,
    #[worth(sensitive)]
    pub supplier: Option<BoundedString<16>>,
}

/// A supplier every branch shares; an order keeps it alive.
#[derive(WorthEntity)]
#[worth(name = "cad.supplier", scope = home)]
pub struct Supplier {
    pub name: BoundedString<32>,
}

#[derive(WorthEntity)]
#[worth(name = "cad.order")]
pub struct Order {
    #[worth(weak_ref = "supplier of record on the order")]
    pub supplier: EntityRef<Supplier>,
}

/// A mount point that exists only while some part holds it.
#[derive(WorthEntity)]
#[worth(name = "cad.mount")]
pub struct Mount {
    pub label: BoundedString<16>,
}

#[derive(WorthRelation)]
#[worth(name = "cad.holds", from = Part, to = Mount, min_reachability = 1)]
pub struct Holds;

#[derive(WorthRelation)]
#[worth(name = "cad.attached", from = Part, to = Part, acyclic, no_self_edge)]
pub struct Attached;

#[worth_query_decl::listing(name = "cad.parts_at_x", from = Part, ability = Read, order_by(y), limit = 2)]
pub struct PartsAtX {
    pub x: i64,
}

#[worth_query_decl::listing(name = "cad.parts_by_name", from = Part, public, order_by(name), limit = 2)]
pub struct PartsByName;

#[worth_query_decl::listing(name = "cad.costly", from = Part, ability = ReadSensitive, order_by(name))]
pub struct Costly {
    #[worth(on = cost, cmp = ">=")]
    pub at_least: i64,
}

#[derive(WorthIndex)]
#[worth(name = "cad.parts_by_x", on = Part, ordered(x))]
pub struct ByX;

#[derive(WorthIndex)]
#[worth(name = "cad.part_notes", on = Part, bm25(notes))]
pub struct PartNotes;

/// The holes of one part are at most 100 deep in total.
pub struct DrillBudget;

impl ::worth_query_decl::__macro::WorthDeclaration for DrillBudget {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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

impl ::worth_query_decl::__macro::WorthDeclaration for TwoVaultsPerScope {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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

impl ::worth_query_decl::__macro::WorthDeclaration for VaultCeiling {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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

/// The refusal of every test producer that may decline its question.
#[derive(Clone, Debug, PartialEq, ProducerRefusal)]
#[worth(name = "suite.turned_down")]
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
    resources: [CadHooks],
    declare: [
        DrillBudget,
        TwoVaultsPerScope,
        VaultCeiling,
        Release,
        ByX,
        PartNotes,
        RegionsByArea,
        RegionsByTag,
        Part,
        Hole,
        Vault,
        Region,
        Mount,
        Supplier,
        Order,
        EditCad,
        InsertPart,
        InsertPartKeyed,
        SetPartX,
        SetPartY,
        SetPartCost,
        DeletePart,
        InsertVaultSecret,
        SetVaultPin,
        AttachVaultBlob,
        SetVaultDrawing,
        ApplyBatch,
        Retag,
        QueryPartsAtX,
        Stray,
        Invoice,
        OrderedKeyedParts,
        FilePart,
        LapseAttach,
        LapseReadRow,
        RunHomeOp,
        StandingCheck,
        Drafted,
        Released,
        Unit,
        GovUnit,
        PartsAtX,
        PartsByName,
        Costly,
        PartCount,
        PartAudit,
        Screening,
        Attached,
        Holds,
    ],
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
pub fn config_at(clock: Arc<dyn worth_query_open::Clock>) -> HomeConfig {
    HomeConfig::new(HOME, clock, worth_query_open::CursorKey::new([7; 32]))
        .birth_key(paired_key())
        .action_issuer::<Invoice, _>(issuer())
}

/// A budget of `work_units` work units and `charged_bytes` charged bytes.
pub fn budget(work_units: u64, charged_bytes: u64) -> worth_query_host::ExecutionBudget {
    let ceiling = |ceiling| std::num::NonZeroU64::new(ceiling).expect("a positive ceiling");
    worth_query_host::ExecutionBudget::bounded(ceiling(work_units), ceiling(charged_bytes))
}

pub fn open_on(media: impl Media + 'static, config: HomeConfig) -> Home<Cad> {
    cad(worth_query_open::HomeBuilder::<Cad>::new(media, config))
        .open()
        .expect("the cad home opens")
        .0
}

pub fn open_on_with_hooks(
    media: impl Media + 'static,
    config: HomeConfig,
    hooks: CadHooks,
) -> Home<Cad> {
    cad_with_hooks(
        worth_query_open::HomeBuilder::<Cad>::new(media, config),
        hooks,
    )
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
        cost: x.saturating_mul(10),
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

#[track_caller]
pub(crate) fn assert_outside_class(error: &worth_query_host::Error) {
    assert!(
        matches!(
            worth_query_runtime::error_inner(error),
            worth_query_runtime::ErrorInner::ProducerDefect {
                defect: worth_relational::ProducerDefect::OutsideClass,
                ..
            }
        ),
        "{error:?}"
    );
}
