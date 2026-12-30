//! Group directory admission after planning, including encoded key overhead.
use super::*;
use worth_relational::{GroupInputs, SPILL_THRESHOLD_BYTES};
use worth_value::{encode_column, InlineBytes};

fn grouped() -> Race {
    let group = GroupInputs {
        name: "team.score_group",
        row: MEMBER,
        owner: TEAM,
        via: OWNER,
        fields: vec![SCORE],
        output: WINNER,
        reference: RANK,
        key: TAG,
    };
    Race::new(members().managed_group(group).unwrap().build().unwrap())
}

#[test]
fn the_complete_group_key_must_fit_inline() {
    let db = grouped();
    let bytes = |n| Value::Bytes(InlineBytes::try_new(vec![0; n]).unwrap());
    let overhead = encode_column(&vec![bytes(0)]).unwrap().as_bytes().len();
    for width in [SPILL_THRESHOLD_BYTES - 1, SPILL_THRESHOLD_BYTES] {
        let mut tx = db.begin(&db.genesis, 1);
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let member = tx.create_child(MEMBER, team).unwrap();
        tx.put(member, OWNER, vec![Value::Entity(team)]).unwrap();
        let key = vec![bytes(width - overhead)];
        assert_eq!(encode_column(&key).unwrap().as_bytes().len(), width);
        tx.put(member, SCORE, key).unwrap();
        let result = Prepared::seal_tx(
            tx,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            db.store.blobs(),
            &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
        );
        if width < SPILL_THRESHOLD_BYTES {
            result.unwrap();
        } else {
            assert!(
                matches!(result, Err(Error::Value(worth_value::Error::OverBudget {
                what: "indexed key bytes", maximum
            })) if maximum == (SPILL_THRESHOLD_BYTES - 1) as u64)
            );
        }
    }
}

#[macro_use]
#[path = "../../../../../tools/verus/verus_macros.rs"]
mod verus_macros;
#[path = "../../../src/kernel/group_occupancy.rs"]
mod occupancy;

#[test]
fn two_births_in_one_commit_cannot_overwrite_one_address() {
    use worth_relational::{cell, RowKey, SystemCluster};

    let db = grouped();
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let table = TableId::derive("team.score_group");
    // Force the same directory item for two distinct full keys. Both births
    // are planned from the empty opening image before either is published.
    let slot =
        RowKey::system(SystemCluster::Groups, team, WINNER).with_item(EntityId::new(table, 7, 0));
    let rows = tx.draft_and_remap().0;
    assert!(occupancy::group_ready(false, false));
    let [first, second] = [10, 20].map(|score| {
        assert!(rows.get(&slot).unwrap().is_none());
        let (_, add) = occupancy::group_move(false, true, false);
        let (count, birth, _) = occupancy::group_step(0, 0, u64::from(add)).unwrap();
        assert!(birth);
        let bytes = encode_column(&vec![Value::Int(score)]).unwrap();
        cell(vec![
            Value::Entity(EntityId::new(table, score as u64, 0)),
            Value::UInt(count),
            Value::Bytes(InlineBytes::try_new(bytes.into_vec()).unwrap()),
        ])
    });
    assert_ne!(first, second);
    let mut publish = |entry| {
        let admitted = occupancy::admit_group_birth(rows.get(&slot).unwrap().is_some());
        if admitted {
            rows.put(slot, entry).unwrap();
        }
        admitted
    };
    assert!(publish(first.clone()));
    assert!(!publish(second));
    assert_eq!(rows.get(&slot).unwrap(), Some(first));
}
