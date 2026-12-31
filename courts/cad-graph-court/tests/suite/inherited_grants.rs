//! A row inherits its owner's grants through the one relation its table
//! declares. What that costs follows the edges the row has: a program with
//! many other tables, each inheriting through a relation of its own, adds
//! nothing to it.
use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, RelationKind, Rights};
use worth_home::{Home, HomeConfig};
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{AspectDecl, RelationDecl, Schema, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

const PART: TableId = TableId::new(30);
const HOLE: TableId = TableId::new(31);
const SIZE: SchemaAspectId = SchemaAspectId::new(31);
const SHARED: ScopeKey = ScopeKey::__from_raw_storage(1);
const AUDIENCE: EntityId = EntityId::new(TableId::new(99), 7, 0);
const HOLES: usize = 300;
/// The relation a hole inherits through, and two it only points through,
/// one ordered before it and one after.
const VIA: u32 = 5_000;
const LOOSE: [u32; 2] = [4_999, 5_001];

/// Holes of one shared part beside holes of one withheld, in a program
/// where `others` more tables inherit from a part.
fn home(others: u32) -> (Home, Vec<EntityId>) {
    let others = (0..others).map(|at| (TableId::new(1_000 + at), 4_000 + at * 6));
    let mut policy = RebacPolicy::new();
    let mut schema =
        Schema::builder()
            .table(PART)
            .aspect(AspectDecl::field(SIZE, HOLE, FieldPolicy::Open));
    for (table, kind) in others.chain([(HOLE, VIA)]) {
        policy = policy.inherit_through(RelationKind::new(kind));
        schema = schema
            .table(table)
            .relation(RelationDecl::new(kind, table, PART));
    }
    for kind in LOOSE {
        schema = schema.relation(RelationDecl::new(kind, HOLE, PART));
    }
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema.policy(policy).build().unwrap(),
        HomeConfig::new(HomeId::from_bytes([9; 16]), cad_graph_court::clock())
            .birth_key(super::paired_key()),
    )
    .unwrap()
    .0;
    let act = home.act(MAIN, |tx| {
        tx.set_principal(AUDIENCE, true)?;
        let shared = tx.create(PART, 1, SHARED)?;
        let withheld = tx.create(PART, 1, SHARED)?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(98), 1, 0),
            AUDIENCE,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Entity(shared),
        ))?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(98), 2, 0),
            AUDIENCE,
            Rights::of(&[Ability::Enter, Ability::Read, Ability::Commit]),
            GrantTarget::Branch(MAIN),
        ))?;
        let mut holes = Vec::new();
        for (owner, other) in [(shared, withheld), (withheld, shared)] {
            for _ in 0..HOLES {
                let hole = tx.create(HOLE, 1, SHARED)?;
                tx.put(hole, SIZE, vec![Value::Int(1)])?;
                tx.relate(VIA, hole, owner)?;
                for kind in LOOSE {
                    tx.relate(kind, hole, other)?;
                }
                if owner == shared {
                    holes.push(hole);
                }
            }
        }
        Ok(holes)
    });
    let mut holes = act.unwrap().0;
    holes.sort_unstable();
    (home, holes)
}

/// Pages loaded to read every hole from cold, and what was disclosed.
fn read(others: u32) -> (u64, bool) {
    let (home, holes) = home(others);
    home.checkpoint().unwrap();
    let view = home.view(MAIN, AUDIENCE, None).unwrap();
    let before = home.tree_loads().unwrap();
    let rows = view.scan_fields(HOLE, None, &[SIZE], None).unwrap();
    let loads = home.tree_loads().unwrap() - before;
    let mut seen: Vec<_> = rows.iter().map(|(row, _)| row.entity()).collect();
    seen.sort_unstable();
    (loads, seen == holes)
}

#[test]
fn reading_inherited_rows_costs_the_same_however_many_relations_inherit() {
    let (few, many) = (read(1), read(200));
    assert!(few.1 && many.1, "the shared part's holes and no others");
    assert_eq!(many.0, few.0);
}

#[test]
fn writing_an_inherited_row_costs_the_same_however_many_relations_inherit() {
    let write = |others| {
        let (home, holes) = home(others);
        home.checkpoint().unwrap();
        let before = home.tree_loads().unwrap();
        let mut tx = home.begin(MAIN, Some(AUDIENCE.into())).unwrap();
        for &hole in &holes {
            tx.put(hole, SIZE, vec![Value::Int(2)]).unwrap();
        }
        home.commit(tx).into_result().unwrap();
        home.tree_loads().unwrap() - before
    };
    assert_eq!(write(200), write(1));
}
