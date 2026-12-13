//! Compare publication wakes with recomputing every posture independently.
//! Observe callbacks before polling, which could otherwise mask a missed move.
use super::*;
use worth_home::ForkNote;
use worth_relational::DurabilityPolicy;

fn read(id: u64, subject: EntityId) -> Grant {
    Grant::allow(
        EntityId::new(TableId::new(95), id, 0),
        subject,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
}

#[test]
fn expired_and_pending_grants_do_not_expand_a_status_change() {
    let home = home();
    let expired = read(1, principal(2)).expiring_at(Timestamp::from_unix_micros(999_999));
    let pending = read(2, principal(3)).starting_at(Timestamp::from_unix_micros(1_000_001));
    home.act(MAIN, |tx| {
        tx.grant(&expired)?;
        tx.grant(&pending)
    })
    .unwrap();
    let pages: Vec<_> = (1..=1024)
        .map(|i| home.subscribe(MAIN, principal(i)).unwrap())
        .collect();
    let calls = woken(&pages[0]);
    let before = home.live_posture_checks().unwrap();
    home.act(MAIN, |tx| tx.set_principal(principal(1), true))
        .unwrap();
    assert_eq!(home.live_posture_checks().unwrap() - before, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(pages[1..]
        .iter()
        .all(|page| page.poll().unwrap().lagged == 0));
}

#[test]
fn only_due_windows_join_the_changed_principal_and_poll_consumes_a_deadline() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let start = Timestamp::from_unix_micros(1_000_002);
    let end = Timestamp::from_unix_micros(1_000_004);
    let users = [1, 2, 3, 4].map(principal);
    let timed = read(1, users[1]).starting_at(start).expiring_at(end);
    let polled = read(2, users[2]).starting_at(start);
    home.act(MAIN, |tx| {
        tx.grant(&timed)?;
        tx.grant(&polled)
    })
    .unwrap();
    let pages = users.map(|u| home.subscribe(MAIN, u).unwrap());
    let calls = pages.each_ref().map(woken);
    for tick in 1..=5 {
        time.advance(Duration::from_micros(1)).unwrap();
        if tick == 2 {
            assert_eq!(pages[2].poll().unwrap().lagged, 1);
        }
        let prior = home.live_posture_checks().unwrap();
        home.act(MAIN, |tx| tx.set_principal(users[0], tick % 2 == 1))
            .unwrap();
        let due = u64::from(tick == 2 || tick == 4);
        assert_eq!(
            home.live_posture_checks().unwrap() - prior,
            1 + due,
            "tick {tick}"
        );
        assert_eq!(
            calls.each_ref().map(|n| n.swap(0, Ordering::SeqCst)),
            [1, due as usize, 0, 0]
        );
        // Leave the timed watch unpolled across both transitions.
    }
    assert_eq!(pages[1].poll().unwrap().lagged, 2);
}

#[test]
fn delegated_dependencies_follow_removal_replacement_and_restoration() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let users = [1, 2, 3, 4, 5, 6].map(principal);
    let [owner, middle, role, member, other, replacement] = users;
    let item = labelled(&home, "delegated", 1);
    let visible = || home.view(MAIN, member, None).unwrap().exists(item).unwrap();
    let parent = read(1, owner).delegable();
    // A separate window on the owner's lane changes every dependent
    // posture without making the delegated grant outlive its parent.
    let timed = read(4, owner).expiring_at(Timestamp::from_unix_micros(1_000_001));
    let child = read(2, middle).delegated_from(parent.id()).delegable();
    let leaf = read(3, role).delegated_from(child.id());
    home.act(MAIN, |tx| {
        tx.set_principal(member, true)?;
        tx.grant(&timed)?;
        tx.grant(&parent)?;
        tx.grant(&child)?;
        tx.grant(&leaf)?;
        tx.add_member(member, role)
    })
    .unwrap();
    let pages = users.map(|u| home.subscribe(MAIN, u).unwrap());
    let calls = pages.each_ref().map(woken);
    assert!(visible());
    let scan = || users.map(|u| home.posture(MAIN, u).unwrap());
    let mut last = scan();
    let mut checked = home.live_posture_checks().unwrap();
    let mut compare = || {
        let now = scan();
        let mut moves = 0;
        for (i, page) in pages.iter().enumerate() {
            let moved = u64::from(last[i] != now[i]);
            assert_eq!(
                calls[i].swap(0, Ordering::SeqCst),
                moved as usize,
                "watch {i}"
            );
            assert_eq!(page.poll().unwrap().lagged, moved);
            moves += moved;
        }
        let total = home.live_posture_checks().unwrap();
        assert_eq!(total - checked, moves);
        checked = total;
        last = now;
    };
    home.act(MAIN, |tx| tx.set_principal(other, true)).unwrap();
    compare();
    home.act(MAIN, |tx| tx.set_principal(owner, true)).unwrap();
    compare();
    time.advance(Duration::from_micros(1)).unwrap();
    home.act(MAIN, |tx| tx.set_principal(other, false)).unwrap();
    compare();
    home.act(MAIN, |tx| tx.revoke(parent.target(), parent.id()))
        .unwrap();
    compare();
    assert!(!visible());
    home.act(MAIN, |tx| tx.grant(&read(1, replacement).delegable()))
        .unwrap();
    compare();
    assert!(visible());
    home.act(MAIN, |tx| tx.set_principal(owner, false)).unwrap();
    compare();
    home.act(MAIN, |tx| tx.set_principal(replacement, true))
        .unwrap();
    compare();
    home.act(MAIN, |tx| tx.revoke(child.target(), child.id()))
        .unwrap();
    compare();
    assert!(!visible());
    home.act(MAIN, |tx| tx.set_principal(replacement, false))
        .unwrap();
    compare();
}

#[test]
fn branch_grants_select_one_branch_and_status_selects_every_watch_of_the_reader() {
    let home = home();
    let fork = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let reader = principal(2);
    let grant = Grant::allow(
        principal(9),
        reader,
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(fork),
    );
    let pages = [
        (fork, principal(1)),
        (MAIN, reader),
        (fork, reader),
        (fork, reader),
        (MAIN, principal(3)),
    ]
    .map(|(branch, who)| home.subscribe(branch, who).unwrap());
    let calls = pages.each_ref().map(woken);
    let check = |expected| {
        assert_eq!(
            calls.each_ref().map(|n| n.swap(0, Ordering::SeqCst)),
            expected
        );
        for (page, moved) in pages.iter().zip(expected) {
            assert_eq!(page.poll().unwrap().lagged, u64::try_from(moved).unwrap());
        }
    };
    let before = home.live_posture_checks().unwrap();
    home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
    assert_eq!(home.live_posture_checks().unwrap() - before, 2);
    check([0, 0, 1, 1, 0]);
    home.act(MAIN, |tx| tx.set_principal(reader, true)).unwrap();
    assert_eq!(home.live_posture_checks().unwrap() - before, 5);
    check([0, 1, 1, 1, 0]);
}

#[test]
fn revoking_a_fork_copy_only_rechecks_its_branch_until_the_last_holder_leaves() {
    let home = home();
    let group = principal(1025);
    let enter = |id, subject| {
        Grant::allow(
            EntityId::new(TableId::new(95), id, 0),
            subject,
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(MAIN),
        )
    };
    let parent = enter(1, principal(1026)).delegable();
    let child = enter(2, group).delegated_from(parent.id());
    home.act(MAIN, |tx| {
        tx.grant(&parent)?;
        tx.grant(&child)?;
        for slot in 1..=1024 {
            tx.add_member(principal(slot), group)?;
        }
        Ok(())
    })
    .unwrap();
    let fork = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let mut watches: Vec<_> = (1..=1024)
        .map(|slot| (MAIN, principal(slot)))
        .chain([(fork, principal(1))])
        .map(|(branch, reader)| {
            let page = home.subscribe(branch, reader).unwrap();
            let calls = woken(&page);
            let prior = home.posture(branch, reader).unwrap();
            (branch, reader, page, calls, prior)
        })
        .collect();
    let mut checked = home.live_posture_checks().unwrap();
    let mut compare = |expected| {
        let total = home.live_posture_checks().unwrap();
        assert_eq!(total - checked, expected);
        checked = total;
        for (branch, reader, page, calls, prior) in &mut watches {
            let now = home.posture(*branch, *reader).unwrap();
            let moved = now != *prior;
            assert_eq!(moved, *branch == fork || expected == 1025);
            assert_eq!(calls.swap(0, Ordering::SeqCst), usize::from(moved));
            assert_eq!(page.poll().unwrap().lagged, u64::from(moved));
            *prior = now;
        }
    };
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Branch(fork), parent.id()))
        .unwrap();
    compare(1);
    // The fork still references the parent even without a local copy.
    home.act(MAIN, |tx| tx.revoke(parent.target(), parent.id()))
        .unwrap();
    compare(1025);
    home.act(MAIN, |tx| tx.grant(&parent)).unwrap();
    compare(1025);
}
