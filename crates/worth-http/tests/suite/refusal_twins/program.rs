//! A program whose rules, gates, names and edges all reach a partition the
//! requester never reads, and the homes that differ only inside it.

use std::sync::Arc;

use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, ChangedKey, WorthBranchPolicy, WorthGate, WorthInvariant,
};
use worth_query_decl::{
    worth_program, Ability, BlobField, BoundedString, BranchAuthorization, Counter, EntityRef,
    Landing, RebacPolicy, Rights, Scope, ScopeKey, ScopeRows, Timestamp, Violation, WorthAction,
    WorthBranch, WorthEntity, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{Draft, Grant, GrantTarget, Home, HomeId, ReviewedHead, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt};

pub use super::super::bank::Test;

#[derive(WorthEntity)]
#[worth(name = "twin.note")]
pub struct Note {
    pub label: i64,
    #[worth(index(unique_global))]
    pub code: i64,
    #[worth(weak_ref = "quoted note may have been removed")]
    pub points_to: Option<EntityRef<Note>>,
    #[worth(sensitive)]
    pub salary: i64,
    pub count: Counter,
    pub file: Option<BlobField<i64>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "twin.ties", from = Note, to = Note, cross_context, max_in = 1)]
pub struct Ties;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "twin.roles")]
#[repr(u16)]
pub enum Role {
    Main = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "twin.names", entity = Note, role = Role)]
pub struct Names;

/// The visible label a movement may not set while a hidden row alarms or
/// freezes the table.
pub const CONTESTED: i64 = 7;
const ALARM: i64 = 13;
const FREEZE: i64 = 14;
/// Past this the tagged gate refuses, whatever stands elsewhere.
pub const CAP: i64 = 1000;

fn contested(rows: &ScopeRows<'_, Note>, by: i64) -> Result<bool, Violation> {
    let (mut asked, mut held) = (false, false);
    for row in rows.iter().filter(|row| row.exists()) {
        let label = row.get(Note::LABEL)?;
        asked |= label == CONTESTED;
        held |= label == by;
    }
    Ok(asked && held)
}

/// A declared rule over the whole table, hidden rows included.
pub struct NoAlarm;

impl ::worth_query_decl::__macro::WorthDeclaration for NoAlarm {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for NoAlarm {
    const NAME: &'static str = "twin.no_alarm";
    type Entity = Note;

    fn prepare_scope(_: ChangedKey<'_, Note>) -> Scope<Note> {
        Scope::table()
    }

    fn check(_: &Scope<Note>, rows: ScopeRows<'_, Note>) -> Result<(), Violation> {
        match contested(&rows, ALARM)? {
            true => Err(Violation::new("an alarmed table takes no contested label")),
            false => Ok(()),
        }
    }
}

/// The same question asked by a gate that declares no public tag.
pub struct NoFreeze;

impl WorthGate for NoFreeze {
    const NAME: &'static str = "twin.no_freeze";
    type Entity = Note;

    fn prepare_scope(_: &Landing) -> Scope<Note> {
        Scope::table()
    }

    fn check(_: &Landing, _: &Scope<Note>, rows: ScopeRows<'_, Note>) -> Result<(), Violation> {
        match contested(&rows, FREEZE)? {
            true => Err(Violation::new("a frozen table takes no contested label")),
            false => Ok(()),
        }
    }
}

/// A gate whose author published its rule, decided by the written row.
pub struct Capped;

impl WorthGate for Capped {
    const NAME: &'static str = "twin.capped";
    const REASONS: &'static [&'static str] = &["capped"];
    type Entity = Note;

    fn prepare_scope(_: &Landing) -> Scope<Note> {
        Scope::changed()
    }

    fn check(_: &Landing, _: &Scope<Note>, rows: ScopeRows<'_, Note>) -> Result<(), Violation> {
        for row in rows.iter().filter(|row| row.exists()) {
            if row.get(Note::LABEL)? > CAP {
                return Err(Violation::new("a label stays under the cap").with_reason("capped"));
            }
        }
        Ok(())
    }
}

pub struct Guarded;

impl ::worth_query_decl::__macro::WorthDeclaration for Guarded {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Guarded {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "twin.guarded",
        &[
            BranchGateDecl::of::<NoFreeze>(),
            BranchGateDecl::of::<Capped>(),
        ],
        &[],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Guarded)]
pub struct Main;

#[derive(Clone, Default)]
pub struct TwinContext {
    pub rows: Arc<std::sync::OnceLock<Rows>>,
    pub stale: Arc<std::sync::OnceLock<(Home<Twin>, worth_query_decl::EntityId, ReviewedHead)>>,
}

#[derive(WorthAction)]
#[worth(name = "twin.edit", writes(Note, Ties))]
pub struct Edit {}

#[worth_query_host::action(name = "twin.seed_open", writes(Note))]
pub fn seed_open(
    d: &mut Draft<'_, Twin, SeedOpen>,
) -> Result<(EntityRef<Note>, EntityRef<Note>), worth_query_host::Error> {
    d.in_scope(OPEN);
    let shown = d.insert(note(1, 100))?;
    let other = d.insert(note(0, 200))?;
    d.name_entity(shown, "twin.names", b"open")?;
    Ok((shown, other))
}

#[worth_query_host::action(name = "twin.seed_hidden", writes(Note))]
pub fn seed_hidden(
    d: &mut Draft<'_, Twin, SeedHidden>,
) -> Result<EntityRef<Note>, worth_query_host::Error> {
    d.in_scope(SEALED);
    let hidden = d.insert(note(3, HIDDEN_CODE))?;
    d.name_entity(hidden, "twin.names", HIDDEN_NAME)?;
    Ok(hidden)
}

#[worth_query_host::action(name = "twin.setup_label", writes(Note::LABEL))]
pub fn setup_label(
    d: &mut Draft<'_, Twin, SetupLabel>,
    target: EntityRef<Note>,
    label: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(target, Note::LABEL, label)
}

#[worth_query_host::action(name = "twin.setup_sealed", writes(Note, Ties))]
pub fn setup_sealed(
    d: &mut Draft<'_, Twin, SetupSealed>,
    mode: u8,
    hidden: EntityRef<Note>,
    shown: EntityRef<Note>,
) -> Result<(), worth_query_host::Error> {
    match mode {
        0 => Ok(()),
        1 => d.set(hidden, Note::SALARY, 41),
        2 => d.set(hidden, Note::LABEL, ALARM),
        3 => d.set(hidden, Note::LABEL, FREEZE),
        4 => {
            d.set(hidden, Note::POINTS_TO, Some(shown))?;
            d.relate::<Ties>(hidden, shown)
        }
        5 => d.delete(hidden),
        _ => Ok(()),
    }
}

#[worth_query_host::action(
    name = "twin.edit_op",
    writes(Note, Ties),
    with = TwinContext
)]
pub fn edit_op(
    d: &mut Draft<'_, Twin, EditOp>,
    ctx: &TwinContext,
    what: BoundedString<64>,
) -> Result<(), worth_query_host::Error> {
    if what.as_str() == "expect a moved head" {
        let (home, clerk_id, stale) = ctx
            .stale
            .get()
            .ok_or_else(worth_query_host::Error::live_closed)?;
        let clerk = home.session(*clerk_id)?;
        clerk
            .act(Run::reviewed(
                stale,
                worth_query_host::RunKey::unbounded([8; 32]),
                Review {},
            ))?
            .executed()?;
        return Ok(());
    }
    let rows = *ctx
        .rows
        .get()
        .ok_or_else(worth_query_host::Error::live_closed)?;
    super::requests::apply(d, what.as_str(), rows)
}

#[worth_query_host::action(
    name = "twin.about",
    as = AboutOp,
    subject = target,
    writes(Note, Ties),
    with = TwinContext
)]
pub fn about_op(
    d: &mut Draft<'_, Twin, AboutOp>,
    ctx: &TwinContext,
    target: EntityRef<Note>,
) -> Result<(), worth_query_host::Error> {
    let _ = target;
    let rows = *ctx
        .rows
        .get()
        .ok_or_else(worth_query_host::Error::live_closed)?;
    d.set(rows.other, Note::LABEL, 6)
}

#[worth_query_host::action(
    name = "twin.review",
    writes(Note),
    basis = reviewed
)]
pub fn review(_d: &mut Draft<'_, Twin, Review>) -> Result<(), worth_query_host::Error> {
    Err(worth_query_host::Error::live_closed())
}

worth_program! {
    pub struct Twin;
    name: "twin",
    resources: [TwinContext],
    declare: [
        NoAlarm, Guarded, Main, Note, Edit, SeedOpen, SeedHidden, SetupLabel, SetupSealed,
        EditOp, AboutOp, Review, Names, Ties,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

/// Read by the clerk.
pub const OPEN: ScopeKey = ScopeKey::DEFAULT;
/// Read by the teller alone.
pub const SEALED: ScopeKey = ScopeKey::__from_raw_storage(9);
/// The unique code and the name occurrence the hidden row holds.
pub const HIDDEN_CODE: i64 = 500;
pub const HIDDEN_NAME: &[u8] = b"sealed";

/// What stands in the sealed partition: the only difference between homes.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Sealed {
    /// Nothing: no row was ever inserted, its name never born.
    Absent,
    Plain,
    Alarmed,
    Frozen,
    /// The hidden row points at the visible one and ties itself to it.
    Linked,
    /// Deleted: its id names nothing, its name is retired.
    Erased,
}

pub const SEALED_WORLDS: [Sealed; 6] = [
    Sealed::Absent,
    Sealed::Plain,
    Sealed::Alarmed,
    Sealed::Frozen,
    Sealed::Linked,
    Sealed::Erased,
];

/// The rows a request may name.
#[derive(Clone, Copy)]
pub struct Rows {
    pub shown: EntityRef<Note>,
    pub other: EntityRef<Note>,
    pub hidden: EntityRef<Note>,
}

pub struct World {
    pub home: Home<Twin>,
    pub rows: Rows,
}

pub fn note(label: i64, code: i64) -> Note {
    Note {
        label,
        code,
        points_to: None,
        salary: 40,
        count: Counter::new(0),
        file: None,
    }
}

/// Homes alike in every row the clerk reads; `sealed` says what the teller
/// left in the partition the clerk cannot.
pub fn world(sealed: Sealed) -> Test<World> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
    let home = HomeId::from_bytes([8; 16]);
    let config = HomeConfig::new(home, clock, CursorKey::new([4; 32]))
        .birth_key(crate::suite::paired_key()?);
    let ctx = TwinContext::default();
    let (home, _) =
        worth_query_open::HomeBuilder::<Twin>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(ctx.clone())
            .open()?;
    let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    let teller = home.govern(|tx| tx.set_principal(b"teller", true))?.0;
    let all = [Ability::Read, Ability::Write, Ability::ReadSensitive];
    let enter = [Ability::Enter, Ability::Commit, Ability::Read];
    for (label, who, rights, target) in [
        ("clerk.main", clerk, &enter[..], GrantTarget::Branch(MAIN)),
        ("teller.main", teller, &enter[..], GrantTarget::Branch(MAIN)),
        ("clerk.open", clerk, &all[..2], GrantTarget::Scope(OPEN)),
        ("teller.open", teller, &all[..], GrantTarget::Scope(OPEN)),
        (
            "teller.sealed",
            teller,
            &all[..],
            GrantTarget::Scope(SEALED),
        ),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, Rights::of(rights), target)))?;
    }
    let keeper = home.session(teller)?;
    let (shown, other) = keeper.act(Run::fresh(SeedOpen {}))?.executed()?.0;
    let clerk_sess = home.session(clerk)?;
    let stale = *clerk_sess.durable_shown()?.head();
    keeper
        .act(Run::fresh(SetupLabel {
            target: other,
            label: 2,
        }))?
        .executed()?;
    let hidden = if sealed == Sealed::Absent {
        // The shared birth key lets us ask for the same ID even when the row is absent.
        world(Sealed::Plain)?.rows.hidden
    } else {
        keeper.act(Run::fresh(SeedHidden {}))?.executed()?.0
    };
    let mode = match sealed {
        Sealed::Absent => 0,
        Sealed::Plain => 1,
        Sealed::Alarmed => 2,
        Sealed::Frozen => 3,
        Sealed::Linked => 4,
        Sealed::Erased => 5,
    };
    keeper
        .act(Run::fresh(SetupSealed {
            mode,
            hidden,
            shown,
        }))?
        .executed()?;
    let rows = Rows {
        shown,
        other,
        hidden,
    };
    ctx.rows.get_or_init(|| rows);
    ctx.stale.get_or_init(|| (home.clone(), clerk, stale));
    let _ = clerk_sess;
    Ok(World { home, rows })
}
