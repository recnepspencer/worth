//! Twin worlds (S8) for a gate that reads how rows stood: a partition
//! scope reads only its partition, before as after, so a merge bringing a
//! row into the partition Alice reads, from one she may not read, tells
//! her the same readiness whatever the row held there, the same as a merge
//! creating the row there afresh, and the same as the landing decides. How
//! a row she saw there on the head stood is judged.

use worth_authz::{Ability, GateId, GrantTarget};
use worth_id::BranchId;
use worth_relational::{
    BranchPolicyDecl, GateDecl, GateLanding, GateReadiness, GateRefusal, InvariantScope,
    Resolutions, RowBefore, ScopedRow, MAIN,
};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{principal, NODE, SCOPE};
use super::governed::{
    as_principal, fork, govern, grant, home, item, item_in, schema, ALICE, BOB, HIDDEN, NAME,
    NO_BAD, POLICY, PRICE,
};

const FEATURE: BranchId = BranchId::new(1);

/// Refuses a row of the suite's partition labelled `bad` before the
/// movement, wherever it stood.
fn none_was_bad() -> GateDecl {
    let check = |_: &GateLanding,
                 _: InvariantScope,
                 rows: &[ScopedRow],
                 _: worth_relational::CheckReads<'_>| {
        let was_bad = |row: &ScopedRow| match &row.before {
            Some(RowBefore::Stood { aspects, .. }) => {
                matches!(aspects[0].as_deref(), Some([Value::Text(name)]) if &**name == "bad")
            }
            _ => false,
        };
        match rows.iter().any(was_bad) {
            true => Err(GateRefusal::default()),
            false => Ok(()),
        }
    };
    let partition = |_: &_| Ok(InvariantScope::Partition(SCOPE));
    GateDecl::new((NO_BAD, NODE), &[NAME], partition, check)
}

/// What the source brings into Alice's partition beside renaming a row
/// she reads there.
#[derive(Clone, Copy)]
enum Brought {
    Nothing,
    /// A row created in the hidden partition before the fork, labelled so.
    FromHidden(&'static str),
    /// A row created in her partition on the source.
    Fresh,
}

/// The gate's readiness as Alice reviews merging the source into `MAIN`,
/// the row she reads there labelled `shown` before the source renames it,
/// and whether the gate lets the merge land.
fn readiness(shown: &str, brought: Brought) -> (Vec<(GateId, GateReadiness)>, bool) {
    let home = home(schema(
        BranchPolicyDecl::new(POLICY).gate(none_was_bad()),
        None,
    ));
    let merger = [Ability::Enter, Ability::Commit, Ability::Merge];
    grant(&home, ALICE, &merger, GrantTarget::Branch(MAIN));
    let rows = [Ability::Read, Ability::Write];
    grant(&home, ALICE, &rows, GrantTarget::Scope(SCOPE));
    let ((shown, hidden), _) = home
        .act(MAIN, |tx| {
            let hidden = match brought {
                Brought::FromHidden(name) => Some(item_in(tx, HIDDEN, name, 10)?),
                Brought::Nothing | Brought::Fresh => None,
            };
            Ok((item(tx, shown, 10)?, hidden))
        })
        .unwrap();
    assert_eq!(fork(&home), FEATURE);
    home.act(FEATURE, |tx| {
        tx.put(shown, NAME, vec![Value::text("fine")])?;
        if let Some(row) = hidden {
            tx.delete(row)?;
            tx.insert(row, 0, SCOPE)?;
            tx.put(row, NAME, vec![Value::text("moved")])?;
            tx.put(row, PRICE, vec![Value::Int(10)])?;
        }
        if let Brought::Fresh = brought {
            item(tx, "moved", 10)?;
        }
        Ok(())
    })
    .unwrap();
    home.act(MAIN, |tx| item(tx, "main", 1).map(drop)).unwrap();
    govern(&home, MAIN);
    let reviewer = (principal(ALICE).into(), principal(ALICE));
    let (_, readiness) = home
        .ref_transaction(MAIN, reviewer.0)
        .review_merge(
            FEATURE,
            &Resolutions::new(),
            reviewer.1,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    // Landed by Bob, who reads and writes both partitions: only the gate
    // decides it, where Alice herself may not move the hidden row.
    for target in [GrantTarget::Branch(MAIN), GrantTarget::Branch(FEATURE)] {
        grant(&home, BOB, &merger, target);
    }
    for scope in [SCOPE, HIDDEN] {
        grant(&home, BOB, &rows, GrantTarget::Scope(scope));
    }
    let landed = home.merge_branch(MAIN, FEATURE, &as_principal(BOB), None);
    (readiness.gates, landed.is_ok())
}

#[test]
fn a_partition_gate_reads_a_row_brought_from_a_hidden_partition_as_a_fresh_one() {
    let pass = (vec![(NO_BAD, GateReadiness::Pass)], true);
    assert_eq!(readiness("good", Brought::FromHidden("bad")), pass);
    assert_eq!(readiness("good", Brought::FromHidden("good")), pass);
    assert_eq!(readiness("good", Brought::Fresh), pass);
    assert_eq!(readiness("good", Brought::Nothing), pass);
}

#[test]
fn a_partition_gate_judges_how_a_row_it_reads_stood_there() {
    let fail = vec![(NO_BAD, GateReadiness::Fail)];
    assert_eq!(readiness("bad", Brought::Nothing), (fail, false));
}
