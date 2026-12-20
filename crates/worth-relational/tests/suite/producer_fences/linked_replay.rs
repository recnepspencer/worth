//! Replay must defend the invariant even without the original sealed snapshot.
use super::*;
use worth_relational::{RefOp, RootDelta};

#[test]
fn recovery_refuses_a_missing_pointer_endpoint_or_either_missing_half_edge() {
    let relation = RelationDecl::new(VIA, MEMBER, TEAM)
        .laws(&[GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        }])
        .linked_by(OWNER, false);
    let db = Race::new(
        Schema::builder()
            .table(MEMBER)
            .table(TEAM)
            .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
            .relation(relation)
            .build()
            .unwrap(),
    );
    let mut tx = db.begin(&db.genesis, 1);
    let scope = ScopeKey::named("membership");
    let member = tx.create(MEMBER, 0, scope).unwrap();
    let team = tx.create(TEAM, 0, scope).unwrap();
    tx.put(member, OWNER, vec![Value::Entity(team)]).unwrap();
    tx.relate(VIA, member, team).unwrap();
    let (delta, _) = db
        .seal(tx)
        .admit_on_root(&db.genesis, None)
        .unwrap()
        .unwrap();
    let replay = |delta: &RootDelta| {
        apply(
            &db.genesis,
            &db.schema,
            delta,
            LogPosition {
                lsn: 1,
                stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1)),
            },
            None,
        )
    };
    let base = Arc::new(replay(&delta).unwrap());
    for (entity, aspect) in [(member, OWNER.get()), (member, VIA), (team, VIA)] {
        let mut broken = delta.clone();
        let writes = writes(&mut broken);
        let before = writes.len();
        writes.retain(|w| w.key.entity() != entity || w.key.aspect().get() != aspect);
        assert_eq!(before, writes.len() + 1);
        assert!(matches!(
            replay(&broken),
            Err(Error::DanglingReference { .. })
        ));
    }

    // Retain only the target deletion. Neither the pointer nor its edge changed.
    let mut tx = db.begin(&base, 2);
    tx.delete(member).unwrap();
    tx.delete(team).unwrap();
    let (mut removal, _) = db.seal(tx).admit_on_root(&base, None).unwrap().unwrap();
    let writes = writes(&mut removal);
    writes.retain(|w| w.key == worth_relational::directory_key(team));
    assert_eq!(writes.len(), 1);
    let at = LogPosition {
        lsn: 2,
        stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(2)),
    };
    assert!(matches!(
        apply(&base, &db.schema, &removal, at, None),
        Err(Error::DanglingReference { .. })
    ));
}

fn writes(delta: &mut RootDelta) -> &mut Vec<worth_relational::LoggedWrite> {
    let RootDelta::Transaction { ops, .. } = delta else {
        panic!("expected a transaction")
    };
    let [RefOp::PublishCommit(commit)] = ops.as_mut_slice() else {
        panic!("expected a single commit")
    };
    &mut commit.writes
}
