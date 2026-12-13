use super::*;
use crate::suite::quint_traces::{int, itf, same_as_committed};

#[test]
fn vote_replay_conflict_and_snapshot_decisions_match_lean() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let support = b.pre_vote(A, a.begin_pre_vote().unwrap()).unwrap();
    let vote = a.campaign(B, support).unwrap();
    let competing = campaign(&mut c, &b);
    let first = b.vote(A, vote).unwrap();
    let retry = b.vote(A, vote).unwrap();
    let rival = b.vote(C, competing).unwrap();
    let t = a.win(B, first).unwrap();
    b.append(A, &a.heartbeat(&t, 0).unwrap()).unwrap();
    let active = b.pre_vote(C, c.begin_pre_vote().unwrap()).unwrap();
    b.step_down();
    let mut lagging_term = node(C);
    let old = b
        .pre_vote(C, lagging_term.begin_pre_vote().unwrap())
        .unwrap();
    assert!(lagging_term.campaign(B, old).is_err());
    let renewed = b
        .pre_vote(C, lagging_term.begin_pre_vote().unwrap())
        .unwrap();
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
    b.acknowledge_archive(point).unwrap();
    let admitted = b.install(B, image);
    let stale = b.vote(C, campaign(&mut c, &node(A))).unwrap();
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
    shorter.step_down();
    voter.step_down();
    let lagging = voter
        .pre_vote(C, shorter.begin_pre_vote().unwrap())
        .unwrap();
    let short = campaign(&mut shorter, &node(A));
    assert_eq!(short.last().term, voter.status().unwrap().last_durable.term);
    assert_eq!(
        short.last().lsn + 1,
        voter.status().unwrap().last_durable.lsn
    );
    let behind = voter.vote(C, short).unwrap();
    let [pre_vote, vote, campaign] = without_custody(vote);
    let actual = [
        first.granted(),
        retry.granted(),
        rival.granted(),
        wrong.is_ok_and(|reply| reply.point().is_some()),
        replay.is_ok_and(|reply| reply.point().is_some()),
        conflict.is_ok_and(|reply| reply.point().is_some()),
        held.is_ok(),
        admitted.is_ok(),
        stale.granted(),
        behind.granted(),
        support.granted(),
        active.granted(),
        old.granted(),
        lagging.granted(),
        pre_vote,
        vote,
        campaign,
        renewed.granted(),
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

fn without_custody(vote: worth_store::RequestVote) -> [bool; 3] {
    let missing = |key| {
        let d = Disks::default();
        let voter = create(&d, key);
        worth_store::Media::remove(&d.witness(), "ballot").unwrap();
        voter
    };
    let probe = node(A).begin_pre_vote().unwrap();
    let d = Disks::default();
    let mut candidate = create(&d, A);
    let grant = node(B)
        .pre_vote(A, candidate.begin_pre_vote().unwrap())
        .unwrap();
    worth_store::Media::remove(&d.witness(), "ballot").unwrap();
    [
        missing(B).pre_vote(A, probe).is_ok_and(|v| v.granted()),
        missing(B).vote(A, vote).is_ok_and(|v| v.granted()),
        candidate.campaign(B, grant).is_ok(),
    ]
}

fn observation(
    op: &str,
    result: bool,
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
        ("result", result.to_string()),
        ("termA", int(a.term)),
        ("termB", int(b.term)),
        ("termC", int(c.term)),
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
    let disk = Disks::default();
    let original = Disks::default();
    let (mut a, mut b, mut c) = (create(&original, A), create(&disk, B), node(C));
    let mut states = vec![observation("init", false, &a, &b, &c)];
    let grant = b.pre_vote(A, a.begin_pre_vote().unwrap()).unwrap();
    states.push(observation("probeA", grant.granted(), &a, &b, &c));
    let ballot = a.campaign(B, grant).unwrap();
    let old = a.win(B, b.vote(A, ballot).unwrap()).unwrap();
    let abandoned = a.barrier(&old, 1, b"minority", &[]).unwrap();
    states.push(observation("electA", grant.granted(), &a, &b, &c));
    let learn = a.pre_vote(C, c.begin_pre_vote().unwrap()).unwrap();
    assert!(c.campaign(A, learn).is_err());
    states.push(observation("learnC", learn.granted(), &a, &b, &c));
    let stale = a.pre_vote(B, b.begin_pre_vote().unwrap()).unwrap();
    states.push(observation("probeB", stale.granted(), &a, &b, &c));
    let new = elect(&mut b, &mut c);
    let point = b.barrier(&new, 2, b"replacement", &[]).unwrap();
    assert_eq!(abandoned.lsn, point.lsn);
    assert_ne!(abandoned.term, point.term);
    states.push(observation("electB", stale.granted(), &a, &b, &c));
    let refusal = b.append(A, &a.heartbeat(&old, 0).unwrap()).unwrap();
    a.observe_append(B, refusal).unwrap();
    states.push(observation(
        "rejectA",
        refusal.point().is_some(),
        &a,
        &b,
        &c,
    ));
    let before = a.status().unwrap();
    let backup = custody::copy_data(&original);
    // Keep A's commit point fixed until the witness has rejected the old tip.
    let ack = a.append(B, &b.replicate(&new, 0).unwrap()).unwrap();
    assert_eq!(b.commit(&new, A, ack).unwrap().point(), point);
    let after = a.status().unwrap();
    assert_eq!(
        (before.last_durable, after.last_durable),
        (abandoned, point)
    );
    assert_eq!(
        (after.term, after.voted_for, after.committed),
        (before.term, before.voted_for, before.committed)
    );
    assert!(a.publish(&old, 3, b"stale", &[]).is_err());
    states.push(observation("commitA", stale.granted(), &a, &b, &c));
    drop(a);
    let restored = ClusterStore::open(backup.media(), original.witness(), settings(), member(A));
    assert!(matches!(restored, Err(Error::InvalidConfig { .. })));
    let mut a = reopen(&original, A);
    states.push(observation("restoreA", restored.is_ok(), &a, &b, &c));
    a.append(B, &b.heartbeat(&new, point.lsn).unwrap()).unwrap();
    assert_eq!(a.committed_record(1).unwrap(), b"replacement");
    let snap = a.snapshot(point, b"snapshot").unwrap();
    a.install(A, snap).unwrap();
    states.push(observation("snapshot", stale.granted(), &a, &b, &c));
    c.append(B, &b.replicate(&new, 0).unwrap()).unwrap();
    states.push(observation("catchC", stale.granted(), &a, &b, &c));
    c.step_down();
    let denied = b.pre_vote(C, c.begin_pre_vote().unwrap()).unwrap();
    states.push(observation("probeC", denied.granted(), &a, &b, &c));
    disk.crash();
    drop(b);
    let mut b = reopen(&disk, B);
    assert!(b.begin_read(&new).is_err());
    states.push(observation("restart", denied.granted(), &a, &b, &c));
    let copy = custody::copy_data(&disk);
    let restored = ClusterStore::open(copy.media(), copy.witness(), settings(), member(B));
    states.push(observation("copy", restored.is_ok(), &a, &b, &c));
    same_as_committed(
        "cluster.itf.json",
        include_str!("../../../../../proofs/quint/store/cluster.itf.json"),
        &itf("voter_recovery/conformance", &states),
    );
}
