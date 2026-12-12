use super::*;
use crate::suite::quint_traces::{int, itf, same_as_committed};

#[test]
fn vote_replay_conflict_and_snapshot_decisions_match_lean() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let vote = a.campaign().unwrap();
    let first = b.vote(A, vote).unwrap();
    let retry = b.vote(A, vote).unwrap();
    let rival = b.vote(C, c.campaign().unwrap()).unwrap();
    let t = a.win(B, first).unwrap();
    let point = a.barrier(&t, 7, b"first", &[]).unwrap();
    agree(&mut a, &mut b, &t);

    // Independent execution with the same term and index but a different
    // prefix models substitutions on the authenticated transport boundary.
    let (mut other, mut voter) = (node(A), node(B));
    let fork = elect(&mut other, &mut voter);
    let divergent = other.barrier(&fork, 7, b"other", &[]).unwrap();
    assert_ne!(point.digest, divergent.digest);
    let wrong = b.append(A, &other.heartbeat(&fork, 1).unwrap());
    let replay = b.append(A, &a.replicate(&t, 0).unwrap());
    let conflict = b.append(A, &other.replicate(&fork, 0).unwrap());
    b.enroll_archive(65536).unwrap();
    let image = b.snapshot(point, b"materialized").unwrap();
    let held = b.install(B, image);
    b.acknowledge_archive(&custody::evidence(point)).unwrap();
    let admitted = b.install(B, image);
    let stale = b.vote(C, c.campaign().unwrap()).unwrap();
    // Another election starts with C one position behind in the same term.
    let (mut leader, mut voter, mut shorter) = (node(A), node(B), node(C));
    let token = elect(&mut leader, &mut voter);
    leader.barrier(&token, 1, b"barrier", &[]).unwrap();
    agree(&mut leader, &mut voter, &token);
    shorter
        .append(A, &leader.replicate(&token, 0).unwrap())
        .unwrap();
    leader.publish(&token, 2, b"published", &[]).unwrap();
    agree(&mut leader, &mut voter, &token);
    let short = shorter.campaign().unwrap();
    assert_eq!(short.last().term, voter.status().unwrap().last_durable.term);
    assert_eq!(
        short.last().lsn + 1,
        voter.status().unwrap().last_durable.lsn
    );
    let behind = voter.vote(C, short).unwrap();
    let actual = [
        first.granted(),
        retry.granted(),
        rival.granted(),
        wrong.is_ok(),
        replay.is_ok(),
        conflict.is_ok(),
        held.is_ok(),
        admitted.is_ok(),
        stale.granted(),
        behind.granted(),
    ]
    .map(u8::from);
    let lean = include_str!("../../../../../proofs/lean/store/ClusterQuorum.lean");
    let vector = lean
        .split_once("def decisionVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0;
    let expected: Vec<_> = vector
        .split(',')
        .map(|s| s.trim().parse::<u8>().unwrap())
        .collect();
    assert_eq!(expected, actual);
    assert_eq!(b.status().unwrap().snapshot_boundary, point);
}

fn observation(
    op: &str,
    a: &ClusterStore,
    b: &ClusterStore,
    c: &ClusterStore,
) -> Vec<(&'static str, String)> {
    let [a, b, c] = [a, b, c].map(|n| n.status().unwrap());
    let term = a.term.max(b.term).max(c.term);
    let leader = [a, b, c]
        .into_iter()
        .find(|s| s.leader && s.term == term)
        .map_or(0, |s| s.local_member[0]);
    vec![
        ("op", format!("\"{op}\"")),
        ("term", int(term)),
        ("leader", int(leader.into())),
        ("vote", int(b.voted_for.map_or(0, |key| key[0].into()))),
        ("firstA", int(a.last_durable.term)),
        ("firstB", int(b.last_durable.term)),
        ("firstC", int(c.last_durable.term)),
        ("committed", int(b.committed.term)),
        ("snap", int(a.snapshot_boundary.term)),
    ]
}

#[test]
fn superseded_append_and_compaction_follow_the_quint_trace() {
    let disk = RamDisk::new();
    let (mut a, mut b, mut c) = (node(A), create(&disk, B), node(C));
    let mut states = vec![observation("init", &a, &b, &c)];
    let old = elect(&mut a, &mut b);
    let abandoned = a.barrier(&old, 1, b"minority", &[]).unwrap();
    states.push(observation("electA", &a, &b, &c));
    let new = elect(&mut b, &mut c);
    let point = b.barrier(&new, 2, b"replacement", &[]).unwrap();
    assert_eq!(abandoned.lsn, point.lsn);
    assert_ne!(abandoned.term, point.term);
    states.push(observation("electB", &a, &b, &c));
    agree(&mut b, &mut a, &new);
    assert!(a.publish(&old, 3, b"stale", &[]).is_err());
    assert_eq!(a.committed_record(1).unwrap(), b"replacement");
    states.push(observation("commitA", &a, &b, &c));
    let snap = a.snapshot(point, b"snapshot").unwrap();
    a.install(A, snap).unwrap();
    states.push(observation("snapshot", &a, &b, &c));
    disk.crash();
    drop(b);
    let mut b = reopen(&disk, B);
    assert!(b.begin_read(&new).is_err());
    states.push(observation("restart", &a, &b, &c));
    same_as_committed(
        "cluster.itf.json",
        include_str!("../../../../../proofs/quint/store/cluster.itf.json"),
        &itf("voter_recovery/conformance", &states),
    );
}
