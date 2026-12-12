//! A failed row placement must leave the same shipping connection usable.
//! Lost checkpoint history, in contrast, requires a fresh base.
use super::*;
use bank_program::{BoundedString, Print, Statement};
use worth_query_host::{ReclaimLimits, ReseedReason, Run};

fn decline(
    w: &World,
    link: &mut Link,
    r: &ReadReplica<Bank>,
    read: impl FnOnce() -> Result<bool, worth_query_host::Error> + Send,
    while_in_flight: impl FnOnce() -> Test,
) -> Test {
    let source = w.home.replica_source(r.site().clone())?;
    std::thread::scope(|scope| -> Test {
        let (done, result) = std::sync::mpsc::sync_channel(1);
        scope.spawn(move || done.send(read()).is_ok());
        for _ in 0..10 {
            link.s.wait(Some(Duration::from_millis(20)))?;
            link.send(&[])?;
            if !link.response.is_empty() {
                break;
            }
        }
        assert!(!link.response.is_empty(), "source must issue a remote read");
        while_in_flight()?;
        let answer = link.request()?;
        assert!(!answer.is_empty(), "decline must wake the source");
        link.send(&answer)?;
        // A digest-only answer must complete before the 500 ms local timeout.
        assert!(result.recv_timeout(Duration::from_millis(250))??);
        Ok(())
    })?;
    assert_eq!(link.c.replica_executions(), 0);
    assert_eq!(source.released_rows(), 0);
    let before = r.status()?.applied;
    w.balance(72)?;
    link.sync(r)?;
    assert_ne!(r.status()?.applied, before);
    assert_eq!(
        r.status()?.main_head,
        Some(w.home.session(w.author)?.pin()?.commit())
    );
    link.read(w, r.site(), false)
}

#[test]
fn oversized_disclosed_row_falls_back_and_shipping_continues() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let session = w.home.session(w.author)?;
    let detail = BoundedString::new("s".repeat(16384))?;
    let (row, _) = session
        .act::<Print, _>(Run::Fresh, w.author, None, |d| {
            d.in_scope(SCOPE);
            d.insert(Statement {
                detail: detail.clone(),
            })
        })?
        .executed()?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    decline(
        &w,
        &mut link,
        &r,
        || Ok(session.replicated_row(row)?.detail == detail),
        || Ok(()),
    )
}

#[test]
fn expired_grant_wakes_local_reader_and_shipping_continues() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    let session = w.home.session(w.author)?;
    decline(
        &w,
        &mut link,
        &r,
        || Ok(session.replicated_row(w.row)?.balance == 50),
        || Ok(w.clock.advance(Duration::from_secs(3))?),
    )
}

#[test]
fn reclaimed_upload_requires_reseed_on_reconnect() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    let before = r.status()?.applied;
    drop(link);
    let author = w.home.session(w.author)?;
    let mut upload = author.blobs().writer()?;
    upload.push(b"temporary upload")?;
    let ticket = upload.commit()?;
    author.blobs().abort_staged(ticket)?;
    let swept = w
        .home
        .storage()
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(swept.objects_removed, 1);
    let mut resumed = Link::new(&w, &server, &client, &r)?;
    resumed.sync(&r)?;
    let status = r.status()?;
    assert_eq!(status.applied, before);
    assert_eq!(status.reseed, Some(ReseedReason::Retired));
    assert_eq!(
        w.home.replica_source(site.clone())?.reseed_reason()?,
        status.reseed
    );
    drop(resumed);
    drop(r);
    assert_eq!(
        open_replica(&w, &disk, &site)?.status()?.reseed,
        Some(ReseedReason::Retired)
    );
    Ok(())
}
