use super::*;

#[test]
fn reconnects_cannot_disrupt_a_live_majority_even_with_an_equal_log() {
    let disks = [Disks::default(), Disks::default(), Disks::default()];
    let [da, db, dc] = &disks;
    let (mut a, mut b, mut c) = (create(da, A), create(db, B), create(dc, C));
    let leader = elect(&mut a, &mut b);
    a.barrier(&leader, 1, b"first", &[]).unwrap();
    agree(&mut a, &mut b, &leader);
    c.append(A, &a.replicate(&leader, 0).unwrap()).unwrap();
    c.step_down();
    let ballots = || {
        disks
            .each_ref()
            .map(|d| (d.data.contents("manifest"), d.custody.contents("ballot")))
    };
    for round in 0..8 {
        if round > 0 {
            a.publish(&leader, 1, &[round], &[]).unwrap();
            agree(&mut a, &mut b, &leader);
        }
        let before = ballots();
        let heartbeat = a.begin_read(&leader).unwrap();
        let ack = b.append(A, &heartbeat).unwrap();
        for _ in 0..4 {
            let probe = c.begin_pre_vote().unwrap();
            assert_eq!(probe.next_term(), 2);
            assert_eq!(probe.last().lsn, 1);
            for (key, voter) in [(A, &a), (B, &b)] {
                let reply = voter.pre_vote(C, probe).unwrap();
                assert!(!reply.granted());
                assert!(c.campaign(key, reply).is_err());
            }
        }
        assert_eq!(ballots(), before);
        assert_eq!(
            a.read_index(&leader, B, ack).unwrap().point(),
            b.status().unwrap().committed
        );
        assert!(a.status().unwrap().leader);
        assert!(b.begin_pre_vote().is_err());
        assert!(a.begin_pre_vote().is_err());
    }
    b.step_down();
    // Even after expiry, the log alone rules C out.
    assert!(!b
        .pre_vote(C, c.begin_pre_vote().unwrap())
        .unwrap()
        .granted());
    let next = elect(&mut b, &mut c);
    assert_eq!(next.term(), 2);
}

#[test]
fn replies_bind_the_sender_round_and_recovered_generation() {
    let d = Disks::default();
    let (mut a, b, mut c) = (create(&d, A), node(B), node(C));
    let first = a.begin_pre_vote().unwrap();
    assert!(b.pre_vote(C, first).is_err());
    assert!(a.pre_vote(A, first).is_err());
    let grant = b.pre_vote(A, first).unwrap();
    assert!(grant.granted());
    assert!(a.campaign(C, grant).is_err());
    assert!(a.campaign(A, grant).is_err());
    c.begin_pre_vote().unwrap();
    assert!(c.campaign(B, grant).is_err());
    a.begin_pre_vote().unwrap();
    assert!(a.campaign(B, grant).is_err());
    d.crash();
    drop(a);
    let mut a = reopen(&d, A);
    let current = a.begin_pre_vote().unwrap();
    assert!(a.campaign(B, grant).is_err());
    assert_eq!(a.status().unwrap().term, 0);
    let reply = b.pre_vote(A, current).unwrap();
    a.campaign(B, reply).unwrap();
    assert!(a.campaign(B, reply).is_err());
    assert!(!a
        .pre_vote(C, c.begin_pre_vote().unwrap())
        .unwrap()
        .granted());
}

#[test]
fn heartbeat_cancels_outstanding_probes_until_the_window_expires() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let leader = elect(&mut a, &mut b);
    let grant = c.pre_vote(B, b.begin_pre_vote().unwrap()).unwrap();
    assert!(grant.granted());
    b.append(A, &a.heartbeat(&leader, 0).unwrap()).unwrap();
    assert!(b.campaign(C, grant).is_err());
    b.step_down();
    assert!(b.campaign(C, grant).is_err());
    assert_eq!(elect(&mut b, &mut c).term(), 2);
}

#[test]
fn newer_log_learns_the_survivors_term_and_wins_on_retry() {
    let disk = Disks::default();
    let (mut a, mut b, mut c) = (node(A), node(B), create(&disk, C));
    let first = elect(&mut b, &mut c);
    b.barrier(&first, 1, b"x1", &[]).unwrap();
    agree(&mut b, &mut c, &first);
    b.step_down();
    assert_eq!(elect(&mut b, &mut a).term(), 2);
    drop(b);
    c.step_down();
    let stale = a.begin_pre_vote().unwrap();
    assert_eq!(stale.next_term(), 3);
    assert!(!c.pre_vote(A, stale).unwrap().granted());
    let request = c.begin_pre_vote().unwrap();
    assert_eq!(request.next_term(), 2);
    let denied = a.pre_vote(C, request).unwrap();
    assert!(!denied.granted());
    assert_eq!(denied.term(), 2);
    assert!(c.campaign(B, denied).is_err());
    assert_eq!(c.status().unwrap().term, 1);
    assert!(c.campaign(A, denied).is_err());
    disk.crash();
    drop(c);
    let mut c = reopen(&disk, C);
    let learned = c.status().unwrap();
    assert_eq!((learned.term, learned.voted_for), (2, None));
    let new = elect(&mut c, &mut a);
    assert_eq!(new.term(), 3);
    c.barrier(&new, 2, b"next", &[]).unwrap();
    a.append(C, &c.replicate(&new, 0).unwrap()).unwrap();
    agree(&mut c, &mut a, &new);
    assert_eq!(a.committed_record(1).unwrap(), b"x1");
}

#[test]
fn restarted_candidate_reports_its_higher_term_to_the_old_leader() {
    let disk = Disks::default();
    let (mut a, mut b, mut c) = (node(A), node(B), create(&disk, C));
    elect(&mut a, &mut b);
    a.step_down();
    let leader = elect(&mut a, &mut b);
    c.append(A, &a.heartbeat(&leader, 0).unwrap()).unwrap();
    c.step_down();
    assert_eq!(campaign(&mut c, &b).term(), 3);
    disk.crash();
    drop(c);
    let mut c = reopen(&disk, C);
    b.append(A, &a.heartbeat(&leader, 0).unwrap()).unwrap();
    let req = c.begin_pre_vote().unwrap();
    assert!(!b.pre_vote(C, req).unwrap().granted());
    let heartbeat = a.heartbeat(&leader, 0).unwrap();
    let reply = c.append(A, &heartbeat).unwrap();
    assert_eq!((reply.term(), reply.point()), (3, None));
    assert!(a.observe_append(B, reply).is_err());
    assert!(a.status().unwrap().leader);
    a.observe_append(C, reply).unwrap();
    assert!(a.heartbeat(&leader, 0).is_err());
    let learned = a.status().unwrap();
    assert_eq!((learned.term, learned.voted_for), (3, None));
    let new = elect(&mut a, &mut c);
    assert_eq!(new.term(), 4);
    let point = a.barrier(&new, 1, b"rejoined", &[]).unwrap();
    assert!(a.commit(&new, C, reply).is_err());
    agree(&mut a, &mut c, &new);
    b.append(A, &a.replicate(&new, 0).unwrap()).unwrap();
    for voter in [a, b, c] {
        assert_eq!(voter.status().unwrap().committed, point);
    }
}
