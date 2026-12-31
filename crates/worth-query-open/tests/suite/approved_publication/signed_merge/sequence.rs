//! A deterministic schedule. Check the observable prefix after each transition.
use super::*;
use worth_query_ops::{OpsSessionBranchesExt, OpsSessionExt};

#[test]
fn seed_909_interleaves_votes_cancellation_contention_and_restart() {
    let mut seed = 909u64;
    for turn in 0..8 {
        let r = Release::new();
        let old = r.actor.pin().unwrap().commit();
        let p = r.signed(1);
        let before = |step| {
            let label = format!("seed 909, prefix {turn}.{step}");
            let head = r.actor.pin().unwrap();
            assert_eq!(head.commit(), old, "{label}");
            assert_eq!(
                r.rows.map(|id| head.row(id).unwrap().amount),
                [0, 0, 0],
                "{label}"
            );
            assert!(
                r.actor.branches().lookup("release/revA").is_err(),
                "{label}"
            );
            assert_eq!(r.actor.branches().tag(MAIN, 7).unwrap(), None, "{label}");
            assert!(
                !r.actor
                    .branches()
                    .protection(r.source)
                    .unwrap()
                    .forbids_delete(),
                "{label}"
            );
        };
        before(0);
        let mut voters = [&r.reviewer, &r.second];
        if seed & 1 == 1 {
            voters.reverse();
        }
        voters[0].branches().approve(p.proposal()).unwrap();
        assert!(r
            .actor
            .prepare_signed_merge(&p, Some(&r.sign_proof(&p)), |_| Ok(()))
            .is_err());
        before(1);
        voters[1].branches().approve(p.proposal()).unwrap();
        let held = r.stage(&p);
        assert!(matches!(r.status(&p), Status::InFlight));
        before(2);
        drop(held);
        assert!(matches!(r.status(&p), Status::Unused));
        before(3);
        let stage = r.stage(&p);
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let inject = seed % 4;
        match inject {
            0 => change(&r.writers[0], r.rows[0], 17),
            1 => {
                r.home
                    .govern(|tx| {
                        tx.revoke(
                            GrantTarget::Branch(MAIN),
                            worth_query_host::grant_named(b"second@main"),
                        )
                    })
                    .unwrap();
            }
            2 => {
                r.actor.branches().create("release/revA").unwrap();
            }
            _ => {}
        }
        let result = r.actor.publish_signed_merge(stage);
        let published = matches!(result, Ok(Status::Published(_)));
        assert_eq!(
            published,
            inject == 3,
            "seed 909, prefix {turn}.4, {result:?}"
        );
        let (actor, key, digest) = (r.actor.principal(), p.ticket(), p.digest());
        drop((p, r.actor, r.writers, r.home, r.reviewer, r.second));
        r.disk.crash();
        let home = open(&r.disk, clock());
        let session = home.session(actor).unwrap();
        let replay = session.signed_merge_status(key, digest).unwrap();
        let head = session.pin().unwrap();
        let label = format!("seed 909, prefix {turn}.5");
        assert_eq!(matches!(replay, Status::Published(_)), published, "{label}");
        assert_eq!(head.commit() != old, published, "{label}");
        assert_eq!(
            r.rows.map(|id| head.row(id).unwrap().amount),
            if published { [1, 1, 3] } else { [0, 0, 0] },
            "{label}"
        );
        assert_eq!(
            session.branches().tag(MAIN, 7).unwrap(),
            published.then_some(head.commit()),
            "{label}"
        );
        assert_eq!(
            session
                .branches()
                .protection(r.source)
                .unwrap()
                .forbids_delete(),
            published,
            "{label}"
        );
    }
}
