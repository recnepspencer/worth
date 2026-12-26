//! Rows settled from several owners' rows, disclosed by their witnesses.

mod budget;
mod disclosure;
mod held_reads;
mod records;
mod wakes;

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, Reader, Schema, SchemaBuilder, Tx, MAIN,
};
use worth_store::RamDisk;
use worth_value::{InlineBytes, Value};

use super::fixture::{clock, open, principal};

/// An authored part. `MEETS` names the parts it settles one row with.
const PART: TableId = TableId::new(31);
const PAIR: TableId = TableId::new(32);
const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);
const MEETS: SchemaAspectId = SchemaAspectId::new(2);
const GAP: SchemaAspectId = SchemaAspectId::new(3);

/// Where each owner keeps its parts, and one more place.
const OWNERS: [ScopeKey; 3] = [scope(11), scope(12), scope(13)];
const APART: ScopeKey = scope(14);
const DENIED: ScopeKey = scope(15);

const READER: EntityId = principal(1);

const fn scope(raw: u64) -> ScopeKey {
    ScopeKey::__from_raw_storage(raw)
}

/// Parts whose stored partners settle one row. `twin` settles nothing.
fn parts(twin: bool) -> SchemaBuilder {
    let settle = DerivedDecl::tracked(OUTPUT, move |reads, part| {
        let Some(met) = reads.get(part, MEETS)? else {
            return Ok(DerivedOutput::Absent);
        };
        let gap = met.first().cloned().into_iter().collect();
        let witnesses = met.iter().filter_map(|value| match value {
            Value::Entity(other) => Some(*other),
            _ => None,
        });
        if !twin {
            let fields = vec![(GAP, gap)];
            reads.emit_witnessed(PAIR, InlineBytes::default(), fields, witnesses.collect())?;
        }
        Ok(DerivedOutput::Absent)
    });
    Schema::builder()
        .table(PART)
        .table(PAIR)
        .aspect(AspectDecl::field(OUTPUT, PART, FieldPolicy::Open))
        .aspect(AspectDecl::fields(MEETS, PART, &[FieldPolicy::Open; 3]))
        .aspect(AspectDecl::field(GAP, PAIR, FieldPolicy::Open))
        .derived(settle.emits(PAIR).witnessed_rows())
}

fn opened(schema: SchemaBuilder) -> Home {
    open(&RamDisk::new(), schema.build().unwrap(), &clock())
}

struct World {
    home: Home,
    /// One part of each owner, in the order of `OWNERS`.
    parts: [EntityId; 3],
}

/// One part of each owner.
fn one_of_each(tx: &mut Tx) -> Result<[EntityId; 3], Error> {
    let [first, second, third] = OWNERS;
    let mut create = |owner| tx.create(PART, 4, owner);
    Ok([create(first)?, create(second)?, create(third)?])
}

/// Three owners' parts, not yet settled together.
fn apart(twin: bool) -> World {
    let home = opened(parts(twin));
    let parts = home.act(MAIN, one_of_each).unwrap().0;
    World { home, parts }
}

/// The same parts, settled into one row of all three.
fn world(twin: bool) -> World {
    let world = apart(twin);
    world.act(|tx| meet(tx, world.parts, 7));
    world
}

/// Settles one row of `parts` with `gap`, by the first of them.
fn meet(tx: &mut Tx, [first, second, third]: [EntityId; 3], gap: u64) -> Result<(), Error> {
    let fields = [
        Value::UInt(gap),
        Value::Entity(second),
        Value::Entity(third),
    ];
    tx.put(first, MEETS, fields.to_vec())
}

impl World {
    fn act<T>(&self, act: impl Fn(&mut Tx) -> Result<T, Error>) -> T {
        self.home.act(MAIN, act).unwrap().0
    }

    /// Lets the reader enter `MAIN` and read the rows of `scopes`.
    fn admit(&self, scopes: &[ScopeKey]) {
        self.act(|tx| {
            tx.set_principal(READER, true)?;
            super::fixture::lifecycle(tx, READER, MAIN)
        });
        for &scope in scopes {
            self.act(|tx| tx.grant(&reads(scope)));
        }
    }

    fn revoke(&self, scope: ScopeKey) {
        let grant = reads(scope);
        self.act(|tx| tx.revoke(grant.target(), grant.id()));
    }

    fn view(&self) -> worth_relational::ReadView {
        self.home.view(MAIN, READER, None).unwrap()
    }

    fn settled(&self) -> Vec<EntityId> {
        self.view().entities(PAIR, None).unwrap()
    }

    /// The settled row as someone who reads everything finds it.
    fn pair(&self) -> EntityId {
        let auditor = principal(2);
        super::fixture::admit(&self.home, auditor, OWNERS[0], &[Ability::Read]);
        for (slot, scope) in (20..).zip(OWNERS.into_iter().chain([APART])) {
            let id = EntityId::new(TableId::new(96), slot, 0);
            let rights = Rights::of(&[Ability::Read]);
            let grant = Grant::allow(id, auditor, rights, GrantTarget::Scope(scope));
            self.act(|tx| tx.grant(&grant));
        }
        let view = self.home.view(MAIN, Reader::from(auditor), None).unwrap();
        let rows = view.entities(PAIR, None).unwrap();
        assert_eq!(rows.len(), 1, "one row settled");
        rows[0]
    }
}

fn reads(scope: ScopeKey) -> Grant {
    let id = EntityId::new(TableId::new(96), scope.get(), 0);
    let rights = Rights::of(&[Ability::Read]);
    Grant::allow(id, READER, rights, GrantTarget::Scope(scope))
}

pub(super) fn observations(mask: usize) -> (usize, usize) {
    let world = apart(false);
    let granted: Vec<_> = OWNERS
        .into_iter()
        .enumerate()
        .filter_map(|(n, scope)| (mask & (1 << n) != 0).then_some(scope))
        .collect();
    world.admit(&granted);
    let watch = world.home.subscribe(MAIN, READER).unwrap();
    watch
        .narrow(worth_relational::WatchFootprint::new().with(PAIR, GAP))
        .unwrap();
    world.act(|tx| meet(tx, world.parts, 7));
    let (changes, lagged) = super::fixture::told(&watch);
    assert_eq!(lagged, 0);
    (
        world.view().entities(PAIR, None).unwrap().len(),
        changes.len(),
    )
}
