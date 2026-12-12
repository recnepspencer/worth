//! Declaring a co-disclosure class over a home written without it: the
//! class joins the rule set a branch is checked against, so a branch
//! written before it is pending, and reconciling, migrating or merging it
//! in refuses while a cluster mixes a sheet's cells with another table's
//! rows, or a grant or deny names a cell, until the home is made lawful.
//! Grants are the home's, so one naming a cell leaves every branch
//! pending, even one holding no commit.

use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, RebacPolicy, Rights};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{
    no_note, no_record, DurabilityPolicy, Error, Home, MergeOptions, RelationDecl, RolloutPosture,
    Schema, SchemaBuilder, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphBreach, GraphLaw, ManualClock};

use super::co_disclosure_world::{CELL, CELLS, HIDDEN, LOOSE, SHEET};
use super::fixture::{clock, config, SCOPE};

const READER: EntityId = EntityId::new(TableId::new(95), 1, 0);
const MIGRATOR: EntityId = EntityId::new(TableId::new(95), 2, 0);
const MIGRATING: EntityId = EntityId::new(TableId::new(94), 1, 0);
const NAMING: EntityId = EntityId::new(TableId::new(94), 2, 0);

fn sheets(relation: RelationDecl) -> SchemaBuilder {
    let tables = Schema::builder().table(SHEET).table(CELL).table(LOOSE);
    tables
        .relation(relation)
        .policy(CELLS.inherited(RebacPolicy::new()))
        .program_transitions(Ability::Approve)
}

/// Sheets, cells and loose rows, the cells pointing at their sheet; with
/// `classed`, the cells are disclosed with it. `MIGRATOR` may migrate.
fn program(classed: bool) -> Schema {
    let builder = sheets(CELLS.relation());
    let builder = match classed {
        true => builder.disclosed_with(CELL, SHEET, CELLS.via),
        false => builder,
    };
    builder.build().expect("the sheets program is valid")
}

/// A home `build` wrote before the class was declared, closed.
fn built(build: impl FnOnce(&Home)) -> (RamDisk, Arc<ManualClock>) {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = Home::open(RamMedia::new(&disk), program(false), config(&clock))
        .unwrap()
        .0;
    build(&home);
    home.close(no_record).unwrap();
    (disk, clock)
}

/// A home whose `MAIN` committed `write` before the class was declared,
/// closed; `MIGRATOR` holds the transition ability on `MAIN`.
fn before_the_class(
    write: impl FnOnce(&mut Tx) -> Result<(), Error>,
) -> (RamDisk, Arc<ManualClock>) {
    built(|home| on_main(home, write))
}

fn on_main(home: &Home, write: impl FnOnce(&mut Tx) -> Result<(), Error>) {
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
}

/// A branch forked from `MAIN`, holding `write`.
fn forked(home: &Home, write: impl FnOnce(&mut Tx) -> Result<(), Error>) -> BranchId {
    let branch = (home.fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)).unwrap();
    home.act(branch, write).unwrap();
    branch
}

fn pending(home: &Home) -> Vec<BranchId> {
    home.reconciliation_status().unwrap().pending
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
fn a_cross_scope_edge_written_during_rollback_loses_class_coverage_across_checkpoints() {
    let written = (RamDisk::new(), clock());
    let home = with_the_class(&written, RolloutPosture::Ratchet);
    let sheet = CELLS.owner_of(1);
    home.act(MAIN, |tx| tx.insert(sheet, 1, SCOPE)).unwrap();
    let rules = home.schema().invariant_digest();
    assert_eq!(home.branch(MAIN).unwrap().reconciled_invariants(), rules);
    home.checkpoint().unwrap();
    home.close(no_record).unwrap();
    drop(home);

    let ordinary = sheets(CELLS.relation().law(GraphLaw::CrossContext))
        .build()
        .unwrap();
    let config = config(&written.1).rollout(RolloutPosture::Ratchet);
    let home = Home::open(RamMedia::new(&written.0), ordinary, config)
        .unwrap()
        .0;
    home.act(MAIN, |tx| {
        let cell = tx.create(CELL, 1, HIDDEN)?;
        tx.relate(CELLS.via, cell, sheet)
    })
    .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    home.checkpoint().unwrap();
    home.close(no_record).unwrap();
    drop(home);

    let home = with_the_class(&written, RolloutPosture::Ratchet);
    assert_eq!(pending(&home), vec![MAIN]);
    let stamp = home.branch(MAIN).unwrap().reconciled_invariants();
    assert!(!stamp.covers(rules));
    assert!(matches!(
        home.reconcile_branch(MAIN),
        Err(Error::Law {
            law: GraphBreach::CrossContext,
            ..
        })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(pending(&home), vec![MAIN]);
}

#[test]
fn a_cluster_mixed_before_the_class_is_refused_when_its_branch_reconciles() {
    let written = before_the_class(|tx| {
        sheet_and_cell(tx)?;
        tx.create(LOOSE, 1, SCOPE).map(drop)
    });
    let home = with_the_class(&written, RolloutPosture::Strict);
    assert_eq!(pending(&home), vec![MAIN]);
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
    assert_eq!(pending(&home), vec![MAIN]);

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
        assert_eq!(pending(&home), vec![MAIN]);
        home.act(MAIN, |tx| tx.revoke(GrantTarget::Entity(cell), NAMING))
            .unwrap();
        home.reconcile_branch(MAIN).unwrap();
        migrate(&home).unwrap();
    }
}

#[test]
fn a_fenced_merge_is_refused_while_a_grant_names_a_cell_and_lands_once_revoked() {
    let read = Rights::of(&[Ability::Read]);
    for three_way in [false, true] {
        let (mut cell, mut source) = (EntityId::new(CELL, 0, 0), MAIN);
        let written = built(|home| {
            on_main(home, |tx| {
                cell = sheet_and_cell(tx)?;
                tx.grant(&Grant::deny(
                    NAMING,
                    READER,
                    read,
                    GrantTarget::Entity(cell),
                ))
            });
            source = forked(home, |tx| tx.create(LOOSE, 2, SCOPE).map(drop));
        });
        let home = with_the_class(&written, RolloutPosture::Ratchet);
        if three_way {
            home.act(MAIN, |tx| tx.create(LOOSE, 3, SCOPE)).unwrap();
        }
        let head = |branch| home.branch(branch).unwrap().head();
        let (before, options) = (head(MAIN), MergeOptions::default());
        let refused = home.merge_branch(MAIN, source, &options, None).map(drop);
        assert!(
            matches!(refused, Err(Error::CoDisclosedGrant { entity }) if entity == cell),
            "{refused:?}"
        );
        assert_eq!(head(MAIN), before, "nothing landed");
        home.act(MAIN, |tx| tx.revoke(GrantTarget::Entity(cell), NAMING))
            .unwrap();
        home.merge_branch(MAIN, source, &options, None).unwrap();
        assert_eq!(head(MAIN) == head(source), !three_way);
        assert!(!pending(&home).contains(&MAIN));
    }
}

#[test]
fn a_grant_naming_a_cell_leaves_even_a_branch_of_no_commit_pending_until_revoked() {
    let (mut cell, read) = (EntityId::new(CELL, 0, 0), Rights::of(&[Ability::Read]));
    let written = built(|home| {
        let gone = forked(home, |tx| {
            cell = sheet_and_cell(tx)?;
            Ok(())
        });
        on_main(home, |tx| {
            tx.grant(&Grant::allow(
                NAMING,
                READER,
                read,
                GrantTarget::Entity(cell),
            ))
        });
        home.delete_branch(gone, None, |_| Ok::<_, Error>(()))
            .unwrap();
    });
    let home = with_the_class(&written, RolloutPosture::Strict);
    let watch = home.watch_reconciliation().unwrap();
    assert_eq!(pending(&home), vec![MAIN], "the home holds the grant");
    let refused = home.reconcile_branch(MAIN).map(drop);
    assert!(
        matches!(refused, Err(Error::CoDisclosedGrant { entity }) if entity == cell),
        "{refused:?}"
    );
    let write = home.act(MAIN, |tx| tx.create(LOOSE, 2, SCOPE)).map(drop);
    assert!(
        matches!(write, Err(Error::BranchNeedsReconciliation { branch }) if branch == MAIN),
        "{write:?}"
    );
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Entity(cell), NAMING))
        .unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
    assert_eq!(watch.poll().unwrap().0.len(), 1, "the pending set emptied");
    home.act(MAIN, |tx| tx.create(LOOSE, 2, SCOPE)).unwrap();
}
