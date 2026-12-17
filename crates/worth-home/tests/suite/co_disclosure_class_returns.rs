//! Gates follow the owner edges of every program a branch runs. A program
//! without the class moves an edge that was an owner edge, in a commit no
//! output reads; when the class returns, the name that edge disclosed is
//! where the class puts it now, not where it stood before. A commit made
//! without the class reads, when a classed program asks why it derived
//! what it did, the gates its classes place.

use std::sync::Arc;

use worth_authz::{Ability, RebacPolicy};
use worth_home::Home;
use worth_id::EntityId;
use worth_relational::{
    CausalBudget, DerivedDecl, DerivedOutput, NameSelection, ResolvedName, MAIN,
};
use worth_store::RamDisk;
use worth_value::{ManualClock, Value};

use super::co_disclosure_world::{int, named_cell, tables, Held, CELLS, SUM, TITLE, VALUE};
use super::fixture::{admit, clock, open, principal, SCOPE};

/// Sheets whose `SUM` shows how the held name resolves for the sheet,
/// woken by its `TITLE` and reading the `VALUE` of the cell that holds the
/// name; cells derive nothing. Without `classed`, each
/// cell is disclosed with itself alone.
fn home(disk: &RamDisk, clock: &Arc<ManualClock>, held: &Held, classed: bool) -> Home {
    let held = held.clone();
    let tables = tables();
    let classes = match classed {
        true => CELLS.declare(tables),
        false => tables.relation(CELLS.relation()),
    };
    let schema = (classes.policy(CELLS.inherited(RebacPolicy::new())))
        .derived(DerivedDecl::tracked(SUM, move |reads, sheet| {
            reads.get(sheet, TITLE)?;
            let resolved = match *held.lock().unwrap() {
                Some(name) => match reads.resolve(name, NameSelection::Exact) {
                    Ok(ResolvedName::Exact(holder)) => {
                        reads.get(holder, VALUE)?;
                        1
                    }
                    Ok(_) => 0,
                    Err(_) => -2,
                },
                None => 0,
            };
            Ok(DerivedOutput::Inline(int(resolved)))
        }))
        .build()
        .expect("the sheets schema is valid");
    open(disk, schema, clock)
}

fn shown(home: &Home, sheet: EntityId) -> Option<Value> {
    let (fields, _) = home.act(MAIN, |tx| tx.get(sheet, SUM)).unwrap();
    fields.and_then(|fields| fields.first().cloned())
}

#[test]
fn an_owner_edge_moved_without_the_class_moves_its_names_gate_when_the_class_returns() {
    let (disk, clock, held) = (RamDisk::new(), clock(), Held::default());
    let sheet = CELLS.owner_of(1);
    let classed = home(&disk, &clock, &held, true);
    let ((loner, name), _) = classed
        .act(MAIN, |tx| {
            let named = named_cell(tx, 1, SCOPE, "loner")?;
            tx.put(sheet, TITLE, int(0))?;
            Ok(named)
        })
        .unwrap();
    assert_eq!(shown(&classed, sheet), Some(Value::Int(0)), "nothing held");
    classed.checkpoint().unwrap();
    classed.close().unwrap();
    drop(classed);

    // Without the class the edge is no owner edge, yet the gates were
    // placed with it as one, and no output has read the name.
    let unclassed = home(&disk, &clock, &held, false);
    let (_, moved) = (unclassed.act(MAIN, |tx| tx.unrelate(CELLS.via, loner, sheet))).unwrap();
    assert_eq!(moved.derived().evaluated, 0, "{:?}", moved.derived());
    unclassed.close().unwrap();
    drop(unclassed);

    let classed = home(&disk, &clock, &held, true);
    *held.lock().unwrap() = Some(name);
    (classed.act(MAIN, |tx| tx.put(sheet, TITLE, int(1)))).unwrap();
    assert_eq!(
        shown(&classed, sheet),
        Some(Value::Int(-2)),
        "the cell that left the sheet keeps its name out of the sheet"
    );
}

#[test]
fn a_cause_read_back_from_before_the_class_resolves_names_where_the_class_puts_them() {
    let (disk, clock, held) = (RamDisk::new(), clock(), Held::default());
    let (sheet, who) = (CELLS.owner_of(1), principal(1));
    let unclassed = home(&disk, &clock, &held, false);
    admit(&unclassed, who, SCOPE, &[Ability::Read]);
    let ((loner, name), _) = (unclassed.act(MAIN, |tx| named_cell(tx, 1, SCOPE, "loner"))).unwrap();
    *held.lock().unwrap() = Some(name);
    let (_, first) = (unclassed.act(MAIN, |tx| tx.put(sheet, TITLE, int(0)))).unwrap();
    assert_eq!(
        shown(&unclassed, sheet),
        Some(Value::Int(-2)),
        "without the class the cell's name is no name of the sheet"
    );
    (unclassed.act(MAIN, |tx| tx.put(sheet, TITLE, int(1)))).unwrap();
    unclassed.checkpoint().unwrap();
    unclassed.close().unwrap();
    drop(unclassed);

    let classed = home(&disk, &clock, &held, true);
    let view = classed.view(MAIN, who, first.commit()).unwrap();
    let budget = CausalBudget {
        max_depth: 4,
        max_nodes: 16,
    };
    let tree = view.why_derived(sheet, SUM, budget).unwrap().unwrap();
    assert!(
        tree.edges.contains(&((sheet, SUM), (loner, VALUE))),
        "the class discloses the cell's name with the sheet: {tree:?}"
    );
}
