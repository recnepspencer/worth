//! A replica's socket sleeps until something is owed: a publication wakes
//! it at once, and an idle one waits for its heartbeat.
use super::*;
use std::sync::mpsc;

/// Steps `link` until nothing is ready for it.
fn settle(link: &mut Link, r: &ReadReplica<Bank>) -> Test {
    link.sync(r)?;
    while link.s.wait(Some(Duration::ZERO))? {
        link.sync(r)?;
    }
    Ok(())
}

#[test]
fn a_commit_wakes_a_parked_replica_at_once_and_ships_what_it_wrote() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    settle(&mut link, &r)?;
    for balance in [91, 92, 93] {
        w.balance(balance)?;
        assert!(link.s.wait(Some(Duration::ZERO))?, "woken by the commit");
        link.sync(&r)?;
        let head = w.home.session(w.author)?.pin()?.commit();
        assert_eq!(r.status()?.main_head, Some(head));
        settle(&mut link, &r)?;
    }
    Ok(())
}

#[test]
fn a_revocation_wakes_a_parked_replica_and_ends_it() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    settle(&mut link, &r)?;
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.reader)?;
    assert!(link.s.wait(Some(Duration::ZERO))?);
    let progress = link.s.step(link.id, &[], Some(&mut link.response))?;
    assert!(progress.closed);
    Ok(())
}

#[test]
fn an_idle_replica_sleeps_until_a_later_commit_rather_than_waking_to_look() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    settle(&mut link, &r)?;
    std::thread::scope(|scope| {
        let (never, later) = mpsc::channel::<()>();
        let w = &w;
        let commit = scope.spawn(move || {
            assert!(later.recv_timeout(Duration::from_millis(600)).is_err());
            w.balance(91).map_err(|error| error.to_string())
        });
        // An unbounded wait ends without readiness only at a deadline.
        assert!(link.s.wait(None)?, "nothing but the commit ends the wait");
        drop(never);
        commit.join().map_err(|_| "the writer panicked")??;
        Ok(())
    })
}
