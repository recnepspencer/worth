//! A small CAD program and the homes, principals and grants the suites
//! share. Every suite opens its own home; nothing is shared across tests.

use std::sync::Arc;

use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, ChangedKey, Counter, RebacPolicy,
    Scope, ScopeRows, SecretField, Violation, WorthBinaryValue, WorthInvariant, WorthManagedIndex,
    WorthMultikeyIndex, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Ability, EntityId, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, Media, RamDisk,
    RamMedia, Rights, ScopeKey, Session, Timestamp,
};

#[derive(WorthSchema)]
#[worth(entity = "cad.part")]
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
    pub drawing: Option<BlobField<Drawing>>,
}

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

worth_program! {
    pub struct Cad;
    name: "cad.core",
    version: 1,
    entities: [Part, Hole, Vault],
    relations: [Attached],
    queries: [PartsAtX, PartsByName, Costly],
    indexes: [ByX, PartNotes],
    rules: [DrillBudget],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub const SCOPE: ScopeKey = ScopeKey::new(0);
pub const HOME: HomeId = HomeId::from_bytes([42; 16]);

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

pub fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock())
}

pub fn open_on(media: impl Media + 'static, config: HomeConfig) -> Home<Cad> {
    Home::<Cad>::open(media, config)
        .expect("the cad home opens")
        .0
}

pub fn ram_home() -> Home<Cad> {
    open_on(RamMedia::new(&RamDisk::new()), config())
}

/// Registers principal `name` holding `abilities` on the shared scope.
pub fn principal(home: &Home<Cad>, name: &str, abilities: &[Ability]) -> EntityId {
    let governance = home.governance();
    let who = governance
        .register_principal(name.as_bytes())
        .expect("registers");
    let grant = Grant::allow(
        governance.grant_id(name.as_bytes()),
        who,
        Rights::of(abilities),
        GrantTarget::Scope(SCOPE),
    );
    governance.grant(&grant).expect("grants");
    who
}

pub const EDITOR: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];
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
    let session = home.session(editor).expect("a session opens");
    (home, session)
}
