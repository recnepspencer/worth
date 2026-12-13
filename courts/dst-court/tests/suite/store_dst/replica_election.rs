//! The oracle knows only which complete proposal reached a second disk.
//! A lost reply must leave that prefix in the next leader's barrier.
use super::{run_matrix, Matrix, Rng, Trace};
use worth_id::HomeId;
use worth_store::{
    ClusterConfig, ClusterGenesis, ClusterStore, FaultEffect, FaultPlan, MediaOp, RamDisk,
    RamMedia, StoreConfig,
};

const KEYS: [[u8; 32]; 3] = [[1; 32], [2; 32], [3; 32]];

#[test]
fn replica_election() {
    run_matrix(&Matrix::new("replica_election", 64, 4), simulate);
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let home = HomeId::from_bytes([10; 16]);
    let config = StoreConfig::new(home);
    let genesis = ClusterGenesis {
        home,
        lineage: [8; 32],
        release: [9; 32],
        cluster_id: [12; 32],
        members: KEYS,
        epoch_floor: 0,
    };
    for step in 0..steps {
        let mut keys = KEYS;
        keys.rotate_left(rng.index(3));
        let [ka, kb, kc] = keys;
        let [ma, mb, mc] = keys.map(|key| ClusterConfig::new(genesis, key).expect("genesis"));
        let [da, db, dc] = keys.map(|_| (RamDisk::new(), RamDisk::new()));
        let create = |disk: &(RamDisk, RamDisk), member| {
            ClusterStore::provision(
                RamMedia::new(&disk.0),
                RamMedia::new(&disk.1),
                config.clone(),
                member,
            )
            .expect("provision")
        };
        let open = |disk: &(RamDisk, RamDisk), member| {
            ClusterStore::open(
                RamMedia::new(&disk.0),
                RamMedia::new(&disk.1),
                config.clone(),
                member,
            )
            .expect("recover")
        };
        let (mut a, mut b, mut c) = (create(&da, ma), create(&db, mb), create(&dc, mc));
        let reached = rng.chance(1, 2);
        let receipt = reached && rng.chance(1, 2);
        let torn = rng.chance(1, 2);
        trace.op(
            step,
            format!(
                "candidate {} reached peer {reached}, receipt {receipt}, torn {torn}",
                ka[0]
            ),
        );
        let probe = a.begin_pre_vote().expect("probe");
        let support = b.pre_vote(ka, probe).expect("pre-vote");
        let req = a.campaign(kb, support).expect("campaign");
        let v = b.vote(ka, req).expect("vote");
        let old = a.win(kb, v).expect("leader");
        a.barrier(&old, 1, b"old", &[]).expect("local");
        let delayed = a.replicate(&old, 0).expect("request");
        if reached {
            let reply = b.append(ka, &delayed).expect("second disk");
            if receipt {
                let _proof = a.commit(&old, kb, reply).expect("receipt");
            }
        }
        db.0.crash();
        db.1.crash();
        drop(b);
        let mut b = open(&db, mb);
        assert_eq!(b.status().expect("status").committed.lsn, 0);
        assert_eq!(
            b.status().expect("status").last_durable.lsn,
            u64::from(reached)
        );
        let probe = b.begin_pre_vote().expect("probe");
        let support = c.pre_vote(kb, probe).expect("pre-vote");
        let req = b.campaign(kc, support).expect("successor");
        let vote = c.vote(kb, req).expect("vote");
        let new = b.win(kc, vote).expect("win");
        let refusal = c.append(ka, &delayed).expect("stale append reply");
        assert_eq!(refusal.point(), None);
        assert_eq!(refusal.term(), new.term());
        a.observe_append(kc, refusal).expect("observe higher term");
        assert!(a.heartbeat(&old, 0).is_err());
        b.barrier(&new, 2, b"new", &[]).expect("barrier");
        let end = 1 + u64::from(reached);
        for i in 0..end {
            let packet = b.replicate(&new, i).expect("next");
            let reply = c.append(kb, &packet).expect("match");
            if i + 1 == end {
                let _proof = b.commit(&new, kc, reply).expect("committed");
                assert!(b.commit(&new, kc, reply).is_err());
            } else {
                assert!(b.commit(&new, kc, reply).is_err());
            }
        }
        da.0.crash();
        da.1.crash();
        drop(a);
        let plan = if torn {
            FaultPlan::crash_at(
                MediaOp::Append,
                1,
                FaultEffect::TornWrite {
                    keep: rng.index(66),
                },
            )
        } else {
            FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashAfter)
        };
        let mut a = ClusterStore::open(
            RamMedia::with_faults(&da.0, plan),
            RamMedia::new(&da.1),
            config.clone(),
            ma,
        )
        .expect("return");
        assert_eq!(
            a.status().expect("status").committed.lsn,
            u64::from(receipt)
        );
        assert!(a.begin_read(&old).is_err());
        let last = b.replicate(&new, end - 1).expect("repair");
        assert!(matches!(
            a.append(kb, &last),
            Err(worth_store::Error::Crashed)
        ));
        drop(a);
        let mut a = open(&da, ma);
        a.append(kb, &last).expect("retry");
        c.append(kb, &b.heartbeat(&new, end).expect("confirmation"))
            .expect("advance");
        for voter in [&a, &b, &c] {
            assert_eq!(voter.status().expect("status").committed.lsn, end);
            if reached {
                assert_eq!(voter.committed_record(1).expect("survivor"), b"old");
            }
            assert_eq!(voter.committed_record(end).expect("barrier"), b"new");
        }
    }
}
