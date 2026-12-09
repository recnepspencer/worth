//! A small domain-neutral schema and in-memory homes for the suite.

use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DeleteRule, DerivedDecl, DerivedOutput, Home, HomeConfig, IndexDecl, InvariantDecl,
    RelationDecl, Schema, Tx, UniqueDecl, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp, Value};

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
/// Two `Int` readings packed in the dense arena.
pub(crate) const READINGS: SchemaAspectId = SchemaAspectId::new(9);
/// `[sensitive: Int, open: Int]`.
pub(crate) const GUARDED: SchemaAspectId = SchemaAspectId::new(10);
/// Node -> node; acyclic; each node has at most one owner; owned.
pub(crate) const OWNS: u32 = 1;
/// Node <-> node; symmetric.
pub(crate) const LINK: u32 = 2;
/// Node -> other; blocks deleting its target.
pub(crate) const GUARDS: u32 = 3;
pub(crate) const SCOPE: ScopeKey = ScopeKey::new(1);

pub(crate) fn schema() -> Schema {
    schema_with(|_, _| {})
}

/// The suite schema, with `producer_seen` called on every derived-output
/// computation.
pub(crate) fn schema_with(
    producer_seen: impl Fn(EntityId, usize) + Send + Sync + 'static,
) -> Schema {
    let open = FieldPolicy::Open;
    Schema::builder()
        .table(NODE)
        .table(OTHER)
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
        .relation(
            RelationDecl::new(OWNS, NODE, NODE)
                .acyclic()
                .cardinality(None, Some(1))
                .owned(),
        )
        .relation(
            RelationDecl::new(LINK, NODE, NODE)
                .symmetric()
                .on_delete(DeleteRule::Detach),
        )
        .relation(RelationDecl::new(GUARDS, NODE, OTHER).on_delete(DeleteRule::Block))
        .unique(UniqueDecl::new(LABEL, 0))
        .one_of(&[ROUND, SQUARE])
        .invariant(InvariantDecl::new(
            "rank is non-negative",
            LABEL,
            |fields| !matches!(fields.get(1), Some(Value::Int(rank)) if *rank < 0),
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
        .index(IndexDecl::Arena { aspect: READINGS })
        .build()
        .expect("the suite schema is valid")
}

pub(crate) fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

pub(crate) fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone())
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

pub(crate) fn label(tx: &mut Tx, name: &str, rank: i64) -> EntityId {
    let node = tx.create(NODE, 0, SCOPE).expect("creates");
    tx.put(
        node,
        LABEL,
        vec![Value::Text(name.into()), Value::Int(rank)],
    )
    .expect("labels");
    node
}

/// Creates a labelled node on `main` and returns it.
pub(crate) fn labelled(home: &Home, name: &str, rank: i64) -> EntityId {
    home.act(MAIN, |tx| Ok(label(tx, name, rank)))
        .expect("commits")
        .0
}

pub(crate) fn principal(slot: u64) -> EntityId {
    EntityId::new(TableId::new(90), slot, 0)
}

/// Activates `who` and grants it `abilities` on `scope`.
pub(crate) fn admit(
    home: &Home,
    who: EntityId,
    scope: ScopeKey,
    abilities: &[Ability],
) -> EntityId {
    let grant = EntityId::new(TableId::new(91), who.slot() * 16 + scope.get(), 0);
    home.act(MAIN, |tx| {
        tx.set_principal(who, true)?;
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
    Value::Text(value.into())
}
