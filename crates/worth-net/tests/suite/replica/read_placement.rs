//! A follower answers only for the exact history its source still shows.
use super::*;
use worth_query_host::ReseedReason;

#[test]
fn a_follower_behind_the_source_never_supplies_the_row() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    w.balance(99)?;
    let clerk = w.home.session(w.author)?;
    std::thread::scope(|scope| -> Test {
        let task = scope.spawn(|| clerk.replicated_row(w.row));
        // Keep the link moving, so a request sent in error would be answered.
        for _ in 0..10 {
            link.s.wait(Some(Duration::from_millis(20)))?;
            link.send(&[])?;
            let answer = link.request()?;
            link.send(&answer)?;
            if task.is_finished() {
                break;
            }
        }
        assert_eq!(task.join().map_err(|_| "read panicked")??.balance, 99);
        Ok(())
    })?;
    assert_eq!(link.c.replica_executions(), 0);
    Ok(())
}

#[test]
fn a_follower_quarantined_after_the_grant_refuses_to_answer() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    let clerk = w.home.session(w.author)?;
    std::thread::scope(|scope| -> Test {
        let task = scope.spawn(|| clerk.replicated_row(w.row));
        for _ in 0..10 {
            link.s.wait(Some(Duration::from_millis(20)))?;
            link.send(&[])?;
            if !link.response.is_empty() {
                break;
            }
        }
        assert!(!link.response.is_empty(), "source must issue a remote read");
        r.require_reseed(ReseedReason::Diverged)?;
        let answer = link.request()?;
        link.send(&answer)?;
        assert_eq!(task.join().map_err(|_| "read panicked")??.balance, 50);
        Ok(())
    })?;
    assert_eq!(link.c.replica_executions(), 0);
    assert_eq!(
        w.home.replica_source(site.clone())?.released_rows(),
        0,
        "the row came from the source"
    );
    Ok(())
}
