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
        components: None,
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
