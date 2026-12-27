//! Reinstalling an earlier rule set after pending writes under a different
//! rule set (`A -> B -> A`) invalidates inherited reconciliation evidence so
//! incomplete noncanonical and isolated-reference markers cannot bypass rules.

use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_id::{SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    cluster_of, AspectDecl, Error, InvariantDecl, InvariantRefusal, InvariantScope, RolloutPosture,
    Schema, ScopedRow, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphBreach, Value};

use super::fixture::{clock, config};

const ITEM: TableId = TableId::new(10);
const AMOUNT: SchemaAspectId = SchemaAspectId::new(1);
const REF: SchemaAspectId = SchemaAspectId::new(2);
const SCOPE_A: ScopeKey = ScopeKey::__from_raw_storage(1);
const SCOPE_B: ScopeKey = ScopeKey::__from_raw_storage(2);

fn bounded_sum(rows: &[ScopedRow]) -> Result<(), InvariantRefusal> {
    let total: i64 = rows
        .iter()
        .filter_map(|r| match r.aspects[0].as_deref() {
            Some([Value::Int(v)]) => Some(*v),
            _ => None,
        })
        .sum();
    if total > 100 {
        return Err(InvariantRefusal("partition limit exceeded".into()));
    }
    Ok(())
}

fn invariant_schema(enforced: bool) -> Schema {
    let builder =
        Schema::builder()
            .table(ITEM)
            .aspect(AspectDecl::field(AMOUNT, ITEM, FieldPolicy::Open));
    let builder = match enforced {
        true => builder.invariant(InvariantDecl::new(
            ("partition sum bounded", ITEM),
            &[AMOUNT],
            |changed| Ok(InvariantScope::Partition(changed.scope)),
            |_, rows, _| bounded_sum(rows),
        )),
        false => builder,
    };
    builder.build().unwrap()
}

fn isolated_schema(isolated: bool) -> Schema {
    let field = AspectDecl::field(REF, ITEM, FieldPolicy::Open);
    let field = if isolated { field.isolated() } else { field };
    Schema::builder().table(ITEM).aspect(field).build().unwrap()
}

#[test]
fn reinstalling_partition_invariant_after_pending_noncanonical_write_enforces_limit() {
    let (disk, clock) = (RamDisk::new(), clock());

    // Schema A: commit an initial row so MAIN carries A's rule-set digest.
    let home = Home::open(
        RamMedia::new(&disk),
        invariant_schema(true),
        config(&clock).rollout(RolloutPosture::Ratchet),
    )
    .unwrap()
    .0;
    home.act(MAIN, |tx| {
        let seed = tx.create(ITEM, cluster_of(SCOPE_B), SCOPE_B)?;
        tx.put(seed, AMOUNT, vec![Value::Int(10)])
    })
    .unwrap();
    home.close().unwrap();
    drop(home);

    // Schema B: invariant removed; write a noncanonical-cluster row in SCOPE_A
    // while pending (no Noncanonical marker written).
    let home = Home::open(
        RamMedia::new(&disk),
        invariant_schema(false),
        config(&clock).rollout(RolloutPosture::Ratchet),
    )
    .unwrap()
    .0;
    assert_eq!(home.reconciliation_status().unwrap().pending, vec![MAIN]);
    home.act(MAIN, |tx| {
        let noncanon = tx.create(ITEM, 0, SCOPE_A)?;
        tx.put(noncanon, AMOUNT, vec![Value::Int(60)])
    })
    .unwrap();
    home.close().unwrap();
    drop(home);

    // Reopen under Schema A: MAIN must remain pending and enforce the 100 cap
    // across the noncanonical row written under B.
    let home = Home::open(
        RamMedia::new(&disk),
        invariant_schema(true),
        config(&clock).rollout(RolloutPosture::Ratchet),
    )
    .unwrap()
    .0;
    assert_eq!(
        home.reconciliation_status().unwrap().pending,
        vec![MAIN],
        "branch written while pending under B must not stay reconciled to A"
    );
    let refused = home.act(MAIN, |tx| {
        let second = tx.create(ITEM, cluster_of(SCOPE_A), SCOPE_A)?;
        tx.put(second, AMOUNT, vec![Value::Int(60)])
    });
    assert!(
        matches!(refused, Err(Error::RuleViolated { .. })),
        "reinstalled partition invariant must count noncanonical row written under B, got {refused:?}"
    );
}

#[test]
fn reinstalling_isolation_after_pending_and_rebased_writes_blocks_target_delete() {
    let (disk, clock) = (RamDisk::new(), clock());

    // Schema A: isolation on; commit a seed row so MAIN carries A's digest.
    let home = Home::open(
        RamMedia::new(&disk),
        isolated_schema(true),
        config(&clock).rollout(RolloutPosture::Ratchet),
    )
    .unwrap()
    .0;
    home.act(MAIN, |tx| tx.create(ITEM, cluster_of(SCOPE_B), SCOPE_B))
        .unwrap();
    home.close().unwrap();
    drop(home);

    // Schema B: isolation off; commit both a direct pending write and a concurrent
    // rebased pending write referencing targets without IsolatedRefs markers.
    let home = Home::open(
        RamMedia::new(&disk),
        isolated_schema(false),
        config(&clock).rollout(RolloutPosture::Ratchet),
    )
    .unwrap()
    .0;
    assert_eq!(home.reconciliation_status().unwrap().pending, vec![MAIN]);
    let mut tx_first = home.begin(MAIN, None).unwrap();
    let mut tx_rebased = home.begin(MAIN, None).unwrap();

    let direct_target = tx_first.create(ITEM, cluster_of(SCOPE_A), SCOPE_A).unwrap();
    let direct_source = tx_first.create(ITEM, cluster_of(SCOPE_A), SCOPE_A).unwrap();
    tx_first
        .put(direct_source, REF, vec![Value::Entity(direct_target)])
        .unwrap();
    home.commit(tx_first).into_result().unwrap();

    let rebased_target = tx_rebased
        .create(ITEM, cluster_of(SCOPE_A), SCOPE_A)
        .unwrap();
    let rebased_source = tx_rebased
        .create(ITEM, cluster_of(SCOPE_A), SCOPE_A)
        .unwrap();
    tx_rebased
        .put(rebased_source, REF, vec![Value::Entity(rebased_target)])
        .unwrap();
    home.commit(tx_rebased).into_result().unwrap();
    home.close().unwrap();
    drop(home);

    // Reopen under Schema A: MAIN must be pending, and deleting either target
    // must refuse with CrossContext.
    let home = Home::open(
        RamMedia::new(&disk),
        isolated_schema(true),
        config(&clock).rollout(RolloutPosture::Ratchet),
    )
    .unwrap()
    .0;
    assert_eq!(
        home.reconciliation_status().unwrap().pending,
        vec![MAIN],
        "branch with pending/rebased writes under B must not stay reconciled to A"
    );
    for (label, target) in [("direct", direct_target), ("rebased", rebased_target)] {
        let refused = home.act(MAIN, |tx| tx.delete(target));
        assert!(
            matches!(
                refused,
                Err(Error::Law {
                    law: GraphBreach::CrossContext,
                    ..
                })
            ),
            "deleting {label} target referenced under B must refuse after reopening A, got {refused:?}"
        );
    }
}
