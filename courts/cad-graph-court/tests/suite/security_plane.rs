//! The security plane is home rows keyed by branch: a revoked branch grant
//! stays revoked through an undo of the commit that revoked it, a fork
//! receives its source's branch grants clamped to a ceiling, and every
//! flag of a branch's protection survives a checkpoint and reopen.

use worth_authz::{Ability, BranchProtection, FieldPolicy, Grant, GrantTarget, Rights};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, Error, ForkGrantCeiling, ForkNote, Home, Schema, Sharing, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use cad_graph_court::{clock, config, SCOPE};

const ITEM: TableId = TableId::new(70);
const VALUE: SchemaAspectId = SchemaAspectId::new(70);
const BOB: EntityId = EntityId::new(TableId::new(99), 42, 0);
const BOB_GRANT: EntityId = EntityId::new(TableId::new(98), 42, 0);
const BOB_ROWS: EntityId = EntityId::new(TableId::new(98), 43, 0);

fn plane_schema() -> Schema {
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::fields(VALUE, ITEM, &[FieldPolicy::Open]))
        .build()
        .expect("the plane schema is valid")
}

fn open(disk: &RamDisk) -> Home {
    Home::open(RamMedia::new(disk), plane_schema(), config(&clock()))
        .expect("the plane home opens")
        .0
}

/// Bob's rights on the rows: reading and writing every row of `SCOPE`.
fn rows_grant() -> Grant {
    Grant::allow(
        BOB_ROWS,
        BOB,
        Rights::of(&[Ability::Read, Ability::Write]),
        GrantTarget::Scope(SCOPE),
    )
}

/// Bob's grant on `MAIN` itself: what he may do on the branch.
fn branch_grant(rights: &[Ability]) -> Grant {
    Grant::allow(
        BOB_GRANT,
        BOB,
        Rights::of(rights),
        GrantTarget::Branch(MAIN),
    )
}

/// Bob writes `value` to `item` on `branch` as himself.
fn bob_writes(
    home: &Home,
    branch: worth_id::BranchId,
    item: EntityId,
    value: i64,
) -> Result<(), Error> {
    let mut tx = home.begin(branch, Some(BOB))?;
    tx.put(item, VALUE, vec![Value::Int(value)])?;
    home.commit(tx).into_result().map(|_| ())
}

#[test]
fn a_branch_grant_revoked_by_a_commit_stays_revoked_after_that_commit_is_undone() {
    let home = open(&RamDisk::new());
    let (item, _) = home
        .act(MAIN, |tx| {
            tx.set_principal(BOB, true)?;
            tx.grant(&rows_grant())?;
            tx.grant(&branch_grant(&[Ability::Enter, Ability::Commit]))?;
            let item = tx.create(ITEM, 1, SCOPE)?;
            tx.put(item, VALUE, vec![Value::Int(0)])?;
            Ok(item)
        })
        .unwrap();
    bob_writes(&home, MAIN, item, 1).expect("S1: Bob's branch grant admits his write");

    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Branch(MAIN), BOB_GRANT)?;
        tx.put(item, VALUE, vec![Value::Int(2)])
    })
    .unwrap();
    assert!(bob_writes(&home, MAIN, item, 3).is_err(), "S2: revoked");

    home.undo(MAIN, None).unwrap();
    let refused = bob_writes(&home, MAIN, item, 4);
    assert!(
        matches!(refused, Err(Error::Authz(_))),
        "the undo of S2 brought Bob's grant back: {refused:?}"
    );
}

#[test]
fn a_fork_receives_its_sources_branch_grants_clamped_to_the_ceiling() {
    let home = open(&RamDisk::new());
    let (item, _) = home
        .act(MAIN, |tx| {
            tx.set_principal(BOB, true)?;
            tx.grant(&rows_grant())?;
            tx.grant(&branch_grant(&[Ability::Enter, Ability::Commit]))?;
            let item = tx.create(ITEM, 1, SCOPE)?;
            tx.put(item, VALUE, vec![Value::Int(0)])?;
            Ok(item)
        })
        .unwrap();
    let full = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let read_only = home
        .fork(
            MAIN,
            worth_relational::ForkPlan {
                durability: DurabilityPolicy::PowerLossDurable,
                ceiling: ForkGrantCeiling::at_most(Rights::of(&[Ability::Enter])),
                protection: worth_relational::ForkProtection::Inherit,
                by: None,
            },
            ForkNote::None,
        )
        .unwrap();
    bob_writes(&home, full, item, 1).expect("an inheriting fork admits Bob's write");
    assert!(
        bob_writes(&home, read_only, item, 1).is_err(),
        "an enter-only ceiling still let Bob commit"
    );
    assert!(home
        .view(read_only, BOB, None)
        .unwrap()
        .get(item, VALUE)
        .unwrap()
        .is_some());

    home.act(MAIN, |tx| tx.revoke(GrantTarget::Branch(MAIN), BOB_GRANT))
        .unwrap();
    bob_writes(&home, full, item, 2).expect("revoking on main reached the fork");
}

#[test]
fn every_flag_of_a_branch_protection_survives_a_checkpoint_and_reopen() {
    let disk = RamDisk::new();
    let protection = BranchProtection::open()
        .forbid_delete()
        .forbid_merge_as_source()
        .forbid_branch_from();
    let branch = {
        let home = open(&disk);
        let branch = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        home.set_sharing(branch, Sharing::Shared(protection), None)
            .unwrap();
        home.checkpoint().unwrap();
        branch
    };
    let home = open(&disk);
    assert_eq!(home.protection(branch).unwrap(), protection);
    assert!(
        home.delete_branch(branch, None, worth_relational::DeleteNote::None)
            .is_err(),
        "forbid_delete was lost"
    );
}

#[test]
fn a_sandbox_that_forbids_merging_out_never_lands_on_an_open_main() {
    let home = open(&RamDisk::new());
    let (item, _) = home
        .act(MAIN, |tx| {
            let item = tx.create(ITEM, 1, SCOPE)?;
            tx.put(item, VALUE, vec![Value::Int(0)])?;
            Ok(item)
        })
        .unwrap();
    let sandbox = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.set_sharing(
        sandbox,
        Sharing::Shared(BranchProtection::open().forbid_merge_as_source()),
        None,
    )
    .unwrap();
    home.act(sandbox, |tx| tx.put(item, VALUE, vec![Value::Int(9)]))
        .unwrap();
    let refused = home.merge_branch(
        MAIN,
        sandbox,
        &worth_relational::MergeOptions::default(),
        None,
    );
    assert!(
        matches!(
            refused,
            Err(Error::Authz(worth_authz::Error::MergeAsSourceForbidden { branch })) if branch == sandbox
        ),
        "{refused:?}"
    );
    let main = home.begin(MAIN, None).unwrap().get(item, VALUE).unwrap();
    assert_eq!(main, Some(vec![Value::Int(0)]), "nothing landed on main");
}
