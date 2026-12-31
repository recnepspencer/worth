//! The signing action writes rows the source created and the target lacks.
use super::*;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

impl Release {
    /// Two rows created on the feature branch after it left `main`.
    fn source_born(&self) -> [EntityRef<Entry>; 2] {
        self.born(&self.writers[0])
    }
    fn born(&self, writer: &Session<Program>) -> [EntityRef<Entry>; 2] {
        writer
            .act(Run::fresh(Edit {}))
            .and_then(Acted::executed)
            .unwrap()
            .0
    }
    fn approve(&self, p: &Plan) {
        for s in [&self.reviewer, &self.second] {
            s.branches().approve(p.proposal()).unwrap();
        }
    }
}

#[test]
fn rows_created_on_the_source_are_signed_and_released_in_one_commit() {
    let r = Release::new();
    let [part, material] = r.source_born();
    let p = r
        .signed_with(
            1,
            vec![
                SignOp::CheckAmount {
                    row: part,
                    expected: 10,
                },
                SignOp::SetAmount {
                    row: part,
                    amount: 11,
                },
                SignOp::SetAmount {
                    row: material,
                    amount: 21,
                },
                SignOp::RelateCites {
                    from: part,
                    to: material,
                },
                SignOp::RelateCites {
                    from: r.rows[2],
                    to: part,
                },
            ],
        )
        .unwrap();
    let main = r.actor.pin().unwrap();
    r.approve(&p);
    let stage = r.stage(&p);
    for row in [part, material] {
        assert!(matches!(
            r.actor.pin().unwrap().row(row),
            Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
    }
    let Status::Published(receipt) = r.actor.publish_signed_merge(stage).unwrap() else {
        panic!("no receipt")
    };
    let info = r.actor.commit_info(receipt.commit).unwrap().unwrap();
    assert_eq!(info.parents().len(), 2);
    assert_eq!(info.parents()[0], main.commit());
    assert_eq!(info.signed_merge_digest(), Some(p.digest()));
    let who = r.actor.principal();
    let rows = r.rows;
    drop((p, main, r.actor, r.writers, r.reviewer, r.second, r.home));
    r.disk.crash();
    let home = open(&r.disk, clock());
    let released = home.session(who).unwrap().pin().unwrap();
    assert_eq!(released.commit(), receipt.commit);
    assert_eq!(
        [part, material, rows[2]].map(|row| released.row(row).unwrap().amount),
        [11, 21, 3]
    );
    assert!(released.edge::<Cites>(part, material).unwrap());
    assert!(released.edge::<Cites>(rows[2], part).unwrap());
}

#[test]
fn rows_of_an_unmerged_branch_stay_absent_to_the_signing_action() {
    let r = Release::new();
    let elsewhere = r.actor.branches().create("elsewhere").unwrap();
    r.writers[1].branches().switch(elsewhere).unwrap();
    let [stranger, _] = r.born(&r.writers[1]);
    let [part, _] = r.source_born();
    let set = r.signed_with(
        1,
        vec![SignOp::SetAmount {
            row: stranger,
            amount: 1,
        }],
    );
    assert!(matches!(set, Err(ref __e) if __e.not_found() == Some(stranger.id())));
    let related = r.signed_with(
        1,
        vec![SignOp::RelateCites {
            from: part,
            to: stranger,
        }],
    );
    assert!(matches!(related, Err(ref __e) if __e.not_found() == Some(stranger.id())));
}

#[test]
fn a_source_that_moves_after_staging_releases_none_of_its_rows() {
    let r = Release::new();
    let [part, _] = r.source_born();
    let p = r
        .signed_with(
            1,
            vec![SignOp::SetAmount {
                row: part,
                amount: 11,
            }],
        )
        .unwrap();
    r.approve(&p);
    let stage = r.stage(&p);
    change(&r.writers[0], part, 99);
    assert!(r.actor.publish_signed_merge(stage).is_err());
    assert!(matches!(r.status(&p), Status::Unused));
    assert!(matches!(
        r.actor.pin().unwrap().row(part),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
}

#[test]
fn a_signature_covers_the_values_written_to_new_rows() {
    let r = Release::new();
    let [part, _] = r.source_born();
    let write = |amount| {
        r.signed_with(1, vec![SignOp::SetAmount { row: part, amount }])
            .unwrap()
    };
    let (shown, swapped) = (write(11), write(12));
    assert_ne!(shown.digest(), swapped.digest());
    r.approve(&shown);
    assert!(r
        .actor
        .prepare_signed_merge(&swapped, Some(&r.sign_proof(&swapped)), |_| Ok(()))
        .is_err());
    assert!(matches!(
        r.actor.publish_signed_merge(r.stage(&shown)),
        Ok(Status::Published(_))
    ));
}
