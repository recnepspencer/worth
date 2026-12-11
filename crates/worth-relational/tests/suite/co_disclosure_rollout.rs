//! Declaring a co-disclosure class over a home written without it: the
//! class joins the rule set a branch is checked against, so a branch
//! written before it is pending, and reconciling or migrating it refuses
//! while a cluster mixes a sheet's cells with another table's rows, or a
//! grant or deny names a cell, until the home is made lawful.

use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, RebacPolicy, Rights};
use worth_id::{EntityId, TableId};
use worth_relational::{no_record, Error, Home, RolloutPosture, Schema, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::ManualClock;

use super::co_disclosure_world::{CELL, CELLS, LOOSE, SHEET};
use super::fixture::{clock, config, SCOPE};

const READER: EntityId = EntityId::new(TableId::new(95), 1, 0);
const MIGRATOR: EntityId = EntityId::new(TableId::new(95), 2, 0);
const MIGRATING: EntityId = EntityId::new(TableId::new(94), 1, 0);
const NAMING: EntityId = EntityId::new(TableId::new(94), 2, 0);

/// Sheets, cells and loose rows, the cells pointing at their sheet; with
/// `classed`, the cells are disclosed with it. `MIGRATOR` may migrate.
fn program(classed: bool) -> Schema {
    let tables = Schema::builder().table(SHEET).table(CELL).table(LOOSE);
    let builder = (tables.relation(CELLS.relation()))
        .policy(CELLS.inherited(RebacPolicy::new()))
        .program_transitions(Ability::Approve);
    let builder = match classed {
        true => builder.disclosed_with(CELL, SHEET, CELLS.via),
        false => builder,
    };
    builder.build().expect("the sheets program is valid")
}

/// A home whose `MAIN` committed `write` before the class was declared,
/// closed; `MIGRATOR` holds the transition ability on `MAIN`.
fn before_the_class(
    write: impl FnOnce(&mut Tx) -> Result<(), Error>,
) -> (RamDisk, Arc<ManualClock>) {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = Home::open(RamMedia::new(&disk), program(false), config(&clock))
        .unwrap()
        .0;
    let approve = Rights::of(&[Ability::Approve]);
    home.act(MAIN, |tx| {
        tx.set_principal(MIGRATOR, true)?;
        tx.grant(&Grant::allow(
            MIGRATING,
            MIGRATOR,
            approve,
            GrantTarget::Branch(MAIN),
        ))?;
        write(tx)
    })
    .unwrap();
    home.close(no_record).unwrap();
    (disk, clock)
}

fn with_the_class((disk, clock): &(RamDisk, Arc<ManualClock>), posture: RolloutPosture) -> Home {
    let config = config(clock).rollout(posture);
    Home::open(RamMedia::new(disk), program(true), config)
        .unwrap()
        .0
}

/// The cell of sheet 1, under it in cluster 1.
fn sheet_and_cell(tx: &mut Tx) -> Result<EntityId, Error> {
    CELLS.create(tx, 1, SCOPE)
}

fn migrate(home: &Home) -> Result<(), Error> {
    home.with_program_transition(MIGRATOR, MAIN, |_| Ok::<_, Error>(()))
        .map(drop)
}

#[test]
fn declaring_a_class_changes_the_rule_set_a_branch_is_checked_against() {
    assert_ne!(
        program(false).invariant_digest(),
        program(true).invariant_digest()
    );
}

#[test]
fn a_cluster_mixed_before_the_class_is_refused_when_its_branch_reconciles() {
    let written = before_the_class(|tx| {
        sheet_and_cell(tx)?;
        tx.create(LOOSE, 1, SCOPE).map(drop)
    });
    let home = with_the_class(&written, RolloutPosture::Strict);
    assert_eq!(home.reconciliation_status().unwrap().pending, vec![MAIN]);
    let write = home.act(MAIN, |tx| tx.create(LOOSE, 2, SCOPE)).map(drop);
    assert!(
        matches!(write, Err(Error::BranchNeedsReconciliation { branch }) if branch == MAIN),
        "{write:?}"
    );
    let reconciled = home.reconcile_branch(MAIN);
    assert!(
        matches!(reconciled, Err(Error::Law { .. })),
        "{reconciled:?}"
    );
    let migrated = migrate(&home);
    assert!(matches!(migrated, Err(Error::Law { .. })), "{migrated:?}");
    assert_eq!(home.reconciliation_status().unwrap().pending, vec![MAIN]);

    let lawful = before_the_class(|tx| sheet_and_cell(tx).map(drop));
    let home = with_the_class(&lawful, RolloutPosture::Strict);
    home.reconcile_branch(MAIN).unwrap();
    home.act(MAIN, |tx| tx.create(LOOSE, 2, SCOPE)).unwrap();
}

#[test]
fn a_grant_or_deny_naming_a_cell_before_the_class_is_refused_until_revoked() {
    let read = Rights::of(&[Ability::Read]);
    for grant in [Grant::allow, Grant::deny] {
        let mut cell = None;
        let written = before_the_class(|tx| {
            let placed = sheet_and_cell(tx)?;
            cell = Some(placed);
            tx.grant(&grant(NAMING, READER, read, GrantTarget::Entity(placed)))
        });
        let cell = cell.unwrap();
        let home = with_the_class(&written, RolloutPosture::Ratchet);
        let refused = |result: Result<(), Error>| matches!(result, Err(Error::CoDisclosedGrant { entity }) if entity == cell);
        assert!(refused(home.reconcile_branch(MAIN).map(drop)));
        assert!(refused(migrate(&home)));
        assert_eq!(home.reconciliation_status().unwrap().pending, vec![MAIN]);
        home.act(MAIN, |tx| tx.revoke(GrantTarget::Entity(cell), NAMING))
            .unwrap();
        home.reconcile_branch(MAIN).unwrap();
        migrate(&home).unwrap();
    }
}
