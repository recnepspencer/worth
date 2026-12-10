//! A small CAD program and the homes, principals and grants the suites
//! share. Every suite opens its own home; nothing is shared across tests.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, ChangedKey, Counter, EntityRef,
    RebacPolicy, Scope, ScopeRows, ScopeSelect, SecretField, SpatialBox, Violation, WorthAction,
    WorthBinaryValue, WorthBranch, WorthInvariant, WorthManagedIndex, WorthMultikeyIndex,
    WorthProducer, WorthQuery, WorthRecord, WorthSchema,
};
use worth_query_host::{
    Ability, AuthChallengePolicy, AuthenticatedEvent, EntityId, FreshAuthIssuer, FreshAuthRequest,
    FreshAuthenticator, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, Media, RamDisk,
    RamMedia, Rights, ScopeKey, Session, Timestamp, MAIN,
};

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

/// Where a user's cursor rests on a part, for as long as the process runs.
#[derive(WorthRecord)]
#[worth(record = "cad.cursor", scope = volatile, key(part))]
pub struct Cursor {
    pub part: EntityRef<Part>,
    pub x: i64,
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
    pub supplier: EntityRef<Supplier>,
}

/// Who is looking at the drawing now.
#[derive(WorthSchema)]
#[worth(entity = "cad.presence", scope = volatile)]
pub struct Presence {
    pub at: i64,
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
            if scope.select() != ScopeSelect::Partition(row.scope_key()) {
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

/// How many parts the reader sees.
#[derive(WorthProducer)]
#[worth(producer = "cad.part_count", evaluation = fresh, output = u64, reads(Part))]
pub struct PartCount;

/// Release branches take no direct write and are never deleted.
#[derive(WorthBranch)]
#[worth(prefix = "release/", forbid_direct_writes, forbid_delete)]
pub struct Release;

worth_program! {
    pub struct Cad;
    name: "cad.core",
    version: 1,
    entities: [Part, Hole, Vault, Region, Mount, Supplier, Order, Presence],
    records: [Drafted, Released, Unit, Cursor],
    relations: [Attached, Holds],
    queries: [PartsAtX, PartsByName, Costly],
    indexes: [ByX, PartNotes, RegionsByArea, RegionsByTag],
    rules: [DrillBudget, TwoVaultsPerScope, VaultCeiling],
    actions: [Retag, Invoice],
    producers: [PartCount],
    branches: [Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub const SCOPE: ScopeKey = ScopeKey::new(0);
pub const HOME: HomeId = HomeId::from_bytes([42; 16]);

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

pub fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock()).cursor_key([7; 32])
}

pub fn open_on(media: impl Media + 'static, config: HomeConfig) -> Home<Cad> {
    Home::<Cad>::open(media, config)
        .expect("the cad home opens")
        .0
}

pub fn ram_home() -> Home<Cad> {
    open_on(RamMedia::new(&RamDisk::new()), config())
}

/// Registers principal `name` holding `abilities` on the shared scope's
/// rows and on the main branch itself, with the branch lifecycle rights
/// they go with there: a reader may enter and fork `MAIN`, a writer may
/// also commit to it. Rights on the branch never stand in for the rows'.
pub fn principal(home: &Home<Cad>, name: &str, abilities: &[Ability]) -> EntityId {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .expect("registers");
    grant(home, (name, who), abilities, GrantTarget::Scope(SCOPE));
    grant(
        home,
        (&format!("{name}@main"), who),
        abilities,
        GrantTarget::Branch(MAIN),
    );
    who
}

/// The rights a grant of `abilities` on `target` holds: on a branch, with
/// the lifecycle rights they go with there ([`on_branch`]).
pub fn rights_on(target: GrantTarget, abilities: &[Ability]) -> Rights {
    match target {
        GrantTarget::Branch(_) => Rights::of(&on_branch(abilities)),
        GrantTarget::Scope(_) | GrantTarget::Entity(_) => Rights::of(abilities),
    }
}

/// `abilities` with the branch lifecycle rights they go with on a branch:
/// anyone granted on it may enter it, a reader may also fork it, and a
/// writer may also commit to it.
pub fn on_branch(abilities: &[Ability]) -> Vec<Ability> {
    let mut held = abilities.to_vec();
    held.push(Ability::Enter);
    if abilities.contains(&Ability::Read) {
        held.push(Ability::Fork);
    }
    if abilities.contains(&Ability::Write) {
        held.push(Ability::Commit);
    }
    held
}

/// Registers `name` able to enter `MAIN` and nothing more: it holds no
/// right on any row.
pub fn entrant<P>(home: &Home<P>, name: &str) -> EntityId {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .expect("registers");
    grant(
        home,
        (&format!("{name}@main"), who),
        &[],
        GrantTarget::Branch(MAIN),
    );
    who
}

/// Grants `who` `abilities` on `target` under the grant id `label`; on a
/// branch, with the lifecycle rights they go with there ([`on_branch`]).
pub fn grant<P>(
    home: &Home<P>,
    (label, who): (&str, EntityId),
    abilities: &[Ability],
    target: GrantTarget,
) {
    let governance = home.governance();
    let id = governance.grant_id(label.as_bytes());
    let grant = Grant::allow(id, who, rights_on(target, abilities), target);
    governance.grant(&grant).expect("grants");
}

pub const EDITOR: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];
/// An editor who may also merge into and delete the branches it holds.
pub const OWNER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
];
/// The partitions besides `SCOPE` the editor of [`editor_home`] also
/// edits; every other principal is granted `SCOPE` alone.
pub const EDITED_ELSEWHERE: [ScopeKey; 2] = [ScopeKey::new(1), ScopeKey::new(2)];
pub const VIEWER: &[Ability] = &[Ability::Read];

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
    let config = config().fresh_auth(policy);
    let config = config.action_issuer::<Invoice, _>(issuer());
    open_on(RamMedia::new(&RamDisk::new()), config)
}
