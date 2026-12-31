//! A small domain-neutral schema and in-memory homes for the suite.

pub(crate) mod checkpoint;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use worth_authz::{
    Ability, BranchProtection, FieldPolicy, Grant, GrantTarget, RebacPolicy, RelationKind, Rights,
};
use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy, Work,
};
use worth_home::{CommitNotice, ForkNote, Home, HomeConfig, MergeOptions, Subscription};
use worth_id::{BranchId, EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Error, IndexDecl, InvariantDecl,
    InvariantRefusal, InvariantScope, NamingScheme, Refusal, RelationDecl, Schema, Sharing, Tx,
    UniqueDecl, Unproduced, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{DeleteRule, GraphLaw};
use worth_value::{ManualClock, Timestamp, Value};

/// Deterministic printable bytes that keep multi-frame WAL fixtures wide
/// even when repeated text would fit in one packed frame.
pub(crate) fn varied_text(row: usize, len: usize) -> String {
    let mut seed = (row as u64).wrapping_add(17);
    (0..len)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            char::from(b'!' + (seed >> 58) as u8)
        })
        .collect()
}

/// The work of a caller that neither bounds nor cancels its request.
pub(crate) fn unbounded_work() -> Work {
    issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    )
}

pub(crate) const NODE: TableId = TableId::new(1);
pub(crate) const OTHER: TableId = TableId::new(2);
/// `[name: Text, rank: Int]`; names are unique per scope, ranks non-negative.
pub(crate) const LABEL: SchemaAspectId = SchemaAspectId::new(1);
pub(crate) const SCORE: SchemaAspectId = SchemaAspectId::new(2);
/// Six `Int` box corners, spatially indexed.
pub(crate) const BOUNDS: SchemaAspectId = SchemaAspectId::new(3);
/// `[text: Text]`, BM25-indexed.
pub(crate) const NOTE: SchemaAspectId = SchemaAspectId::new(4);
/// `[open: Int, sensitive: Int, secret: Secret]`.
pub(crate) const PRIVATE: SchemaAspectId = SchemaAspectId::new(5);
/// Derived from `LABEL`: `[name length: Int]`.
pub(crate) const LENGTH: SchemaAspectId = SchemaAspectId::new(6);
pub(crate) const ROUND: SchemaAspectId = SchemaAspectId::new(7);
pub(crate) const SQUARE: SchemaAspectId = SchemaAspectId::new(8);
/// Two `Int` readings.
pub(crate) const READINGS: SchemaAspectId = SchemaAspectId::new(9);
/// `[sensitive: Int, open: Int]`.
pub(crate) const GUARDED: SchemaAspectId = SchemaAspectId::new(10);
/// Node -> node; acyclic; each node has at most one owner; owned. A grant
/// on an owner covers what it owns.
pub(crate) const OWNS: u32 = 1;
/// Node <-> node; symmetric.
pub(crate) const LINK: u32 = 2;
/// Node -> other; blocks deleting its target.
pub(crate) const GUARDS: u32 = 3;
pub(crate) const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);
/// The naming scheme: births, and splits into three parts.
pub(crate) const NAMES: u32 = 1;

/// Installed grants on a single opening root.
pub(crate) fn listed(home: &Home, target: GrantTarget) -> Vec<Grant> {
    home.begin(MAIN, None).unwrap().list_grants(target).unwrap()
}

pub(crate) fn schema() -> Schema {
    schema_with(|_, _| {})
}

/// The suite schema, with `producer_seen` called on every derived-output
/// computation.
pub(crate) fn schema_with(
    producer_seen: impl Fn(EntityId, usize) + Send + Sync + 'static,
) -> Schema {
    let policy = RebacPolicy::new().inherit_through(RelationKind::new(OWNS));
    suite_schema(policy, producer_seen)
}

/// The suite schema under `policy` instead of its own.
pub(crate) fn schema_under(policy: RebacPolicy) -> Schema {
    suite_schema(policy, |_, _| {})
}

fn suite_schema(
    policy: RebacPolicy,
    producer_seen: impl Fn(EntityId, usize) + Send + Sync + 'static,
) -> Schema {
    let open = FieldPolicy::Open;
    Schema::builder()
        .table(NODE)
        .table(OTHER)
        .naming(NamingScheme::new(NAMES).split_into(&[0, 1, 2]))
        .aspect(AspectDecl::fields(LABEL, NODE, &[open, open]))
        .aspect(AspectDecl::counter(SCORE, NODE, 0, 100))
        .aspect(AspectDecl::fields(BOUNDS, NODE, &[open; 6]))
        .aspect(AspectDecl::fields(NOTE, NODE, &[open]))
        .aspect(AspectDecl::fields(
            PRIVATE,
            NODE,
            &[open, FieldPolicy::Sensitive, FieldPolicy::Secret],
        ))
        .aspect(AspectDecl::fields(LENGTH, NODE, &[open]))
        .aspect(AspectDecl::fields(ROUND, NODE, &[open]))
        .aspect(AspectDecl::fields(SQUARE, NODE, &[open]))
        .aspect(AspectDecl::fields(READINGS, NODE, &[open, open]))
        .aspect(AspectDecl::fields(
            GUARDED,
            NODE,
            &[FieldPolicy::Sensitive, open],
        ))
        .relation(RelationDecl::new(OWNS, NODE, NODE).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::Acyclic,
            GraphLaw::Cardinality {
                max_out: None,
                max_in: Some(1),
            },
            GraphLaw::Owned,
        ]))
        .relation(RelationDecl::new(LINK, NODE, NODE).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::Symmetric,
            GraphLaw::OnDelete(DeleteRule::Detach),
        ]))
        .relation(
            RelationDecl::new(GUARDS, NODE, OTHER)
                .laws(&[GraphLaw::NoSelfEdge, GraphLaw::OnDelete(DeleteRule::Block)]),
        )
        .unique(UniqueDecl::new(LABEL, 0))
        .one_of(&[ROUND, SQUARE])
        .invariant(InvariantDecl::new(
            ("rank is non-negative", NODE),
            &[LABEL],
            |changed| Ok(InvariantScope::Row(changed.entity)),
            |_, rows, _| match rows.iter().any(|row| {
                matches!(row.aspects[0].as_deref().and_then(|f| f.get(1)), Some(Value::Int(rank)) if *rank < 0)
            }) {
                true => Err(InvariantRefusal("a rank below zero".into())),
                false => Ok(()),
            },
        ))
        .derived(DerivedDecl::new(LENGTH, &[LABEL], move |entity, inputs| {
            producer_seen(entity, inputs.len());
            let length = match inputs[0].and_then(|fields| fields.first()) {
                Some(Value::Text(name)) => name.len() as i64,
                _ => 0,
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(length)]))
        }))
        .index(IndexDecl::Spatial { aspect: BOUNDS })
        .index(IndexDecl::Text {
            aspect: NOTE,
            field: 0,
        })
        .index(IndexDecl::Ordered {
            aspect: LABEL,
            field: 1,
        })
        .policy(policy)
        .build()
        .expect("the suite schema is valid")
}

pub(crate) fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

pub(crate) fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone())
        .birth_key(worth_store::BirthKey::new([19; 32]).unwrap())
}

pub(crate) fn open(disk: &RamDisk, schema: Schema, clock: &Arc<ManualClock>) -> Home {
    Home::open(RamMedia::new(disk), schema, config(clock))
        .expect("the home opens")
        .0
}

/// A fresh in-memory home with the suite schema.
pub(crate) fn home() -> Home {
    open(&RamDisk::new(), schema(), &clock())
}

/// What `subscription` was told since its last poll, and what it missed.
pub(crate) fn told(subscription: &Subscription) -> (Vec<Arc<CommitNotice>>, u64) {
    let polled = subscription.poll().expect("polls");
    (polled.changes, polled.lagged)
}

pub(crate) fn label(tx: &mut Tx, name: &str, rank: i64) -> EntityId {
    let node = tx.create(NODE, 0, SCOPE).expect("creates");
    tx.put(node, LABEL, vec![Value::text(name), Value::Int(rank)])
        .expect("labels");
    node
}

/// Creates a labelled node on `main` and returns it.
pub(crate) fn labelled(home: &Home, name: &str, rank: i64) -> EntityId {
    home.act(MAIN, |tx| Ok(label(tx, name, rank)))
        .expect("commits")
        .0
}

pub(crate) const fn principal(slot: u64) -> EntityId {
    EntityId::new(TableId::new(90), slot, 0)
}

/// Lets `who` enter and commit to `branch`: the branch lifecycle rights
/// a writer needs beside its row grants, which they never stand in for.
pub(crate) fn lifecycle(tx: &mut Tx, who: EntityId, branch: BranchId) -> Result<(), Error> {
    let grant = EntityId::new(
        TableId::new(94),
        who.slot().wrapping_mul(64).wrapping_add(branch.get()),
        0,
    );
    tx.grant(&Grant::allow(
        grant,
        who,
        Rights::of(&[Ability::Enter, Ability::Commit]),
        GrantTarget::Branch(branch),
    ))
}

/// Activates `who`, lets it enter and commit to `MAIN`, and grants it
/// `abilities` on `scope`.
pub(crate) fn admit(
    home: &Home,
    who: EntityId,
    scope: ScopeKey,
    abilities: &[Ability],
) -> EntityId {
    let grant = EntityId::new(
        TableId::new(91),
        who.slot().wrapping_mul(16).wrapping_add(scope.get()),
        0,
    );
    home.act(MAIN, |tx| {
        tx.set_principal(who, true)?;
        lifecycle(tx, who, MAIN)?;
        tx.grant(&Grant::allow(
            grant,
            who,
            Rights::of(abilities),
            GrantTarget::Scope(scope),
        ))?;
        Ok(())
    })
    .expect("grants");
    grant
}

pub(crate) fn text(value: &str) -> Value {
    Value::text(value)
}

/// Labels a new node `name` on `branch`.
pub(crate) fn on(home: &Home, branch: BranchId, name: &str) -> EntityId {
    home.act(branch, |tx| Ok(label(tx, name, 1))).unwrap().0
}

pub(crate) const ACTOR: u64 = 40;
/// The actor's read and write grant on `SCOPE`.
pub(crate) const ROWS_GRANT: EntityId = EntityId::new(TableId::new(92), 1, 0);

/// Shares `MAIN` and lets the actor merge `fork` into it, reading and
/// writing the rows of `SCOPE` only.
pub(crate) fn shared_main_with_fork(home: &Home) -> BranchId {
    let actor = principal(ACTOR);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        let grants = [
            (2, &[Ability::Merge][..], GrantTarget::Branch(MAIN)),
            (3, &[Ability::Enter][..], GrantTarget::Branch(fork)),
        ];
        for (slot, abilities, target) in grants {
            let id = EntityId::new(TableId::new(92), slot, 0);
            tx.grant(&Grant::allow(id, actor, Rights::of(abilities), target))?;
        }
        tx.grant(&Grant::allow(
            ROWS_GRANT,
            actor,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        ))
    })
    .unwrap();
    home.set_sharing(MAIN, Sharing::Shared(BranchProtection::open()), None)
        .unwrap();
    fork
}

pub(crate) fn as_actor() -> MergeOptions<'static> {
    MergeOptions {
        actor: Some(principal(ACTOR)),
        ..MergeOptions::default()
    }
}

/// A producer's own refusal, with `reason` as its evidence.
pub fn refused(reason: &str) -> Unproduced {
    Refusal::encode(&reason.to_owned()).map_or_else(Unproduced::Stopped, Unproduced::Refused)
}

/// Whether `error` is the refusal a producer made for `reason`.
pub fn refused_for(error: &Error, reason: &str) -> bool {
    matches!(error, Error::ProducerRefused(refused)
        if refused.refusal.decode::<String>().unwrap() == reason)
}

/// A home whose derived producer runs `race` once, while the next armed
/// commit that recomputes a derived output seals: after its admission was
/// decided, before it publishes.
pub(crate) fn racing_home(race: impl Fn(&Home) + Send + Sync + 'static) -> (Home, Arc<AtomicBool>) {
    let armed = Arc::new(AtomicBool::new(false));
    let handle: Arc<OnceLock<Home>> = Arc::new(OnceLock::new());
    let (trigger, raced) = (armed.clone(), handle.clone());
    let schema = schema_with(move |_, _| {
        if trigger.swap(false, Ordering::SeqCst) {
            race(raced.get().expect("the home is open"));
        }
    });
    let home = open(&RamDisk::new(), schema, &clock());
    assert!(handle.set(home.clone()).is_ok());
    (home, armed)
}
