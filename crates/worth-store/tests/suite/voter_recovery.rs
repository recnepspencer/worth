use crate::{config, home};
use worth_store::{
    ClusterConfig, ClusterGenesis, ClusterLeaderToken, ClusterStore, Error, MemberKey, RamDisk,
    RamMedia, StoreConfig,
};

mod chunked_entries;
mod conformance;
mod custody;
mod persistence;
mod pre_vote;

const A: MemberKey = [1; 32];
const B: MemberKey = [2; 32];
const C: MemberKey = [3; 32];

fn genesis() -> ClusterGenesis {
    ClusterGenesis {
        home: home(7),
        lineage: [8; 32],
        release: [9; 32],
        cluster_id: [10; 32],
        members: [A, B, C],
        epoch_floor: 0,
    }
}
fn member(key: MemberKey) -> ClusterConfig {
    ClusterConfig::new(genesis(), key).unwrap()
}
fn settings() -> StoreConfig {
    config(7).with_segment_bytes(4096)
}
#[derive(Default)]
struct Disks {
    data: RamDisk,
    custody: RamDisk,
}
impl Disks {
    fn media(&self) -> RamMedia {
        RamMedia::new(&self.data)
    }
    fn witness(&self) -> RamMedia {
        RamMedia::new(&self.custody)
    }
    fn crash(&self) {
        self.data.crash();
        self.custody.crash();
    }
}
fn create(disk: &Disks, key: MemberKey) -> ClusterStore {
    ClusterStore::provision(disk.media(), disk.witness(), settings(), member(key)).unwrap()
}
fn reopen(disk: &Disks, key: MemberKey) -> ClusterStore {
    ClusterStore::open(disk.media(), disk.witness(), settings(), member(key)).unwrap()
}
fn node(key: MemberKey) -> ClusterStore {
    create(&Disks::default(), key)
}
fn campaign(a: &mut ClusterStore, b: &ClusterStore) -> worth_store::RequestVote {
    let probe = a.begin_pre_vote().unwrap();
    let support = b.pre_vote(a.status().unwrap().local_member, probe).unwrap();
    a.campaign(b.status().unwrap().local_member, support)
        .unwrap()
}
fn elect(a: &mut ClusterStore, b: &mut ClusterStore) -> ClusterLeaderToken {
    let req = campaign(a, b);
    let vote = b.vote(a.status().unwrap().local_member, req).unwrap();
    a.win(b.status().unwrap().local_member, vote).unwrap()
}
fn agree(a: &mut ClusterStore, b: &mut ClusterStore, token: &ClusterLeaderToken) {
    let key = a.status().unwrap().local_member;
    let peer = b.status().unwrap().local_member;
    let after = a.status().unwrap().last_durable.lsn - 1;
    let packet = a.replicate(token, after).unwrap();
    let ack = b.append(key, &packet).unwrap();
    let committed = a.commit(token, peer, ack).unwrap();
    assert_eq!(Some(committed.point()), ack.point());
    let heartbeat = a.heartbeat(token, committed.point().lsn).unwrap();
    b.append(key, &heartbeat).unwrap();
}

#[test]
fn concurrent_candidates_and_delayed_votes_cannot_revive_a_generation() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let first = campaign(&mut a, &c);
    let rival = campaign(&mut b, &c);
    assert!(!a.vote(B, rival).unwrap().granted());
    assert!(c.vote(B, first).is_err());
    assert!(c.vote([4; 32], first).is_err());
    let vote = c.vote(A, first).unwrap();
    assert!(!c.vote(B, rival).unwrap().granted());
    assert!(a.win(A, vote).is_err());
    let old = a.win(C, vote).unwrap();
    assert!(a.win(C, vote).is_err());
    assert!(a.begin_read(&old).is_err());
    let next = campaign(&mut b, &c);
    let newer = a.vote(B, next).unwrap();
    assert!(a.barrier(&old, 0, b"stale", &[]).is_err());
    assert!(a.win(C, vote).is_err());
    let leader = b.win(A, newer).unwrap();
    assert!(b.barrier(&old, 0, b"wrong loan", &[]).is_err());
    b.step_down();
    assert!(b.barrier(&leader, 0, b"expired", &[]).is_err());
    let fresh = elect(&mut a, &mut b);
    assert!(a.barrier(&old, 0, b"ABA", &[]).is_err());
    a.barrier(&fresh, 0, b"new", &[]).unwrap();
}

#[test]
fn inherited_majority_needs_current_barrier_and_each_read_needs_a_new_response() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let t = elect(&mut a, &mut b);
    a.barrier(&t, 7, b"first", &[]).unwrap();
    let first = a.replicate(&t, 0).unwrap();
    let delayed = b.append(A, &first).unwrap();
    b.step_down();
    let next = elect(&mut b, &mut c);
    let inherited = c.append(B, &b.replicate(&next, 0).unwrap()).unwrap();
    assert!(b.commit(&next, C, inherited).is_err());
    assert!(b.publish(&next, 7, b"early", &[]).is_err());
    assert!(b.barrier(&next, 6, b"regression", &[]).is_err());
    let point = b.barrier(&next, 9, b"new", &[]).unwrap();
    assert!(b.commit(&next, C, inherited).is_err());
    assert!(b.commit(&next, B, delayed).is_err());
    let packet = b.replicate(&next, 1).unwrap();
    let ack = c.append(B, &packet).unwrap();
    assert!(b.commit(&next, A, ack).is_err());
    assert_eq!(b.commit(&next, C, ack).unwrap().point(), point);
    assert!(b.commit(&next, C, ack).is_err());
    assert_eq!(b.committed_record(1).unwrap(), b"first");
    let stale = c.append(B, &b.begin_read(&next).unwrap()).unwrap();
    let fresh = c.append(B, &b.begin_read(&next).unwrap()).unwrap();
    assert!(b.read_index(&next, C, stale).is_err());
    assert!(b.read_index(&next, C, ack).is_err());
    assert_eq!(b.read_index(&next, C, fresh).unwrap().point(), point);
    assert!(b.read_index(&next, C, fresh).is_err());
    assert_eq!(c.status().unwrap().authority_floor, 9);
}

#[test]
fn a_short_heartbeat_proves_only_its_prefix_and_never_trims_the_private_tail() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let t = elect(&mut a, &mut b);
    let first = a.barrier(&t, 4, b"barrier", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    c.append(A, &a.replicate(&t, 0).unwrap()).unwrap();
    let tail = a.publish(&t, 5, b"unacknowledged", &[]).unwrap();
    b.append(A, &a.replicate(&t, 1).unwrap()).unwrap();
    let ack = b.append(A, &a.heartbeat(&t, 1).unwrap()).unwrap();
    assert_eq!(ack.point(), Some(first));
    assert_eq!(b.status().unwrap().last_durable, tail);
    assert_eq!(b.status().unwrap().committed, first);
    assert!(b.committed_record(2).is_err());
    assert!(a.commit(&t, B, ack).is_err());
    c.step_down();
    b.step_down();
    let stale = c.begin_pre_vote().unwrap();
    assert!(!b.pre_vote(C, stale).unwrap().granted());
}

#[test]
fn dependencies_are_required_before_ack_and_survive_cold_recovery() {
    let disk = Disks::default();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let t = elect(&mut a, &mut b);
    let id = a.stage(b"content").unwrap();
    let p = a.barrier(&t, 1, b"delta", &[id]).unwrap();
    let packet = a.replicate(&t, 0).unwrap();
    assert!(b.append(A, &packet).is_err());
    assert_eq!(b.status().unwrap().last_durable.lsn, 0);
    assert_eq!(b.stage(b"content").unwrap(), id);
    assert_eq!(b.append(A, &packet).unwrap().point(), Some(p));
    disk.crash();
    drop(b);
    let b = reopen(&disk, B);
    assert_eq!(b.object(id).unwrap(), b"content");
    assert_eq!(b.status().unwrap().last_durable, p);
    assert_eq!(b.status().unwrap().committed.lsn, 0);
}

#[test]
fn checked_epoch_limit_and_membership_refuse_before_publication() {
    let mut g = genesis();
    g.members = [B, A, C];
    assert!(ClusterConfig::new(g, A).is_err());
    g.members = [A, A, C];
    assert!(ClusterConfig::new(g, A).is_err());
    assert!(ClusterConfig::new(genesis(), [4; 32]).is_err());
    let g = ClusterGenesis {
        epoch_floor: u32::MAX - 1,
        ..genesis()
    };
    let disk = Disks::default();
    let mut a = ClusterStore::provision(
        disk.media(),
        disk.witness(),
        settings(),
        ClusterConfig::new(g, A).unwrap(),
    )
    .unwrap();
    let b = ClusterStore::provision(
        RamMedia::new(&RamDisk::new()),
        RamMedia::new(&RamDisk::new()),
        settings(),
        ClusterConfig::new(g, B).unwrap(),
    )
    .unwrap();
    assert_eq!(campaign(&mut a, &b).term(), u64::from(u32::MAX));
    let prior = disk.data.contents("manifest");
    assert!(matches!(a.begin_pre_vote(), Err(Error::Exhausted)));
    assert_eq!(disk.data.contents("manifest"), prior);
}

#[test]
fn replay_after_wal_sync_protects_the_acknowledged_tail_across_restarts() {
    use worth_store::{FaultEffect, FaultPlan, Media, MediaOp};
    let disk = Disks::default();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let token = elect(&mut a, &mut b);
    let point = a.barrier(&token, 1, b"must survive", &[]).unwrap();
    let packet = a.replicate(&token, 0).unwrap();
    drop(b);
    // The first replacement reserves the boot lease. Crash just before
    // the second, after syncing the WAL but before publishing its end.
    let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, 2, FaultEffect::CrashBefore);
    let mut b = ClusterStore::open(
        RamMedia::with_faults(&disk.data, plan),
        disk.witness(),
        settings(),
        member(B),
    )
    .unwrap();
    assert!(matches!(b.append(A, &packet), Err(Error::Crashed)));
    drop(b);
    let mut b = reopen(&disk, B);
    assert_eq!(b.status().unwrap().last_durable, point);
    let ack = b.append(A, &packet).unwrap();
    assert_eq!(a.commit(&token, B, ack).unwrap().point(), point);
    assert_eq!(b.status().unwrap().committed.lsn, 0);
    drop(b);
    let before = disk.data.contents("manifest").unwrap();
    disk.media()
        .truncate("wal/0000000000000001.wal", 40)
        .unwrap();
    assert!(matches!(
        ClusterStore::open(disk.media(), disk.witness(), settings(), member(B)),
        Err(Error::Corrupt { .. })
    ));
    assert_eq!(disk.data.contents("manifest").unwrap(), before);
}

#[test]
fn isolated_retries_leave_ballot_unchanged() {
    let mut c = node(C);
    for _ in 0..4 {
        assert_eq!(c.begin_pre_vote().unwrap().next_term(), 1);
    }
    let s = c.status().unwrap();
    assert_eq!((s.term, s.voted_for), (0, None));
}

#[test]
fn rolled_back_manifest_refuses_reopen() {
    use worth_store::Media;
    let disk = Disks::default();
    let mut b = create(&disk, B);
    let old = disk.data.contents("manifest").unwrap();
    elect(&mut node(A), &mut b);
    drop(b);
    disk.media().atomic_replace("manifest", &old).unwrap();
    assert!(ClusterStore::open(disk.media(), disk.witness(), settings(), member(B)).is_err());
}
