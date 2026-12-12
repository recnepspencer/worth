use super::*;
use worth_query_host::Media;

#[test]
fn a_damaged_successor_does_not_quarantine_a_healthy_follower() -> Test {
    damaged_wal(Probe::Successor)
}

#[test]
fn a_damaged_tip_is_reported_when_a_caught_up_follower_reattaches() -> Test {
    damaged_wal(Probe::Resume)
}

#[test]
fn an_idle_heartbeat_reports_a_damaged_source_tip() -> Test {
    damaged_wal(Probe::Heartbeat)
}

#[test]
fn a_missing_source_segment_does_not_retire_the_follower() -> Test {
    damaged_wal(Probe::Missing)
}

enum Probe {
    Missing,
    Successor,
    Resume,
    Heartbeat,
}

fn damaged_wal(probe: Probe) -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut connection = Link::registered(&w, &server, &client, &r)?;
    connection.0.sync(&r)?;
    w.balance(72)?;
    if !matches!(probe, Probe::Successor) {
        connection.0.sync(&r)?;
    }
    if matches!(probe, Probe::Resume | Probe::Missing) {
        drop(connection);
        connection = Link::registered(&w, &server, &client, &r)?;
    }
    let (mut link, serving, following) = connection;
    let receipt = r.resume()?;
    let before = r.status()?;
    let file = RamMedia::new(&w.disk)
        .list("wal")?
        .pop()
        .ok_or("source WAL missing")?;
    let name = format!("wal/{file}");
    let log = w.disk.contents(&name).ok_or("missing segment")?;
    let byte = *log.last().ok_or("empty segment")?;
    let offset = log.len() - 1;
    let issue = if matches!(probe, Probe::Missing) {
        RamMedia::new(&w.disk).remove(&name)?;
        worth_net::ReplicaIssue::SourceStorage
    } else {
        assert!(w.disk.corrupt(&name, offset, &[byte ^ 1]));
        worth_net::ReplicaIssue::SourceCorrupt
    };

    if matches!(probe, Probe::Heartbeat) {
        w.clock.advance(Duration::from_secs(11))?;
    }
    let result = link.sync(&r);
    assert_eq!(
        r.status()?.reseed,
        None,
        "source {:?}, follower {:?}",
        serving.status(),
        following.status()
    );
    assert_eq!(r.status()?, before);
    assert_eq!(r.resume()?, receipt);
    assert!(result.is_err(), "a damaged source WAL was accepted");
    assert_eq!(w.home.replica_source(site.clone())?.reseed_reason()?, None);
    assert_eq!(serving.status().last_issue, Some(issue));
    assert_eq!(following.status().last_issue, Some(issue));
    assert_eq!(serving.status().reseeds, 0);
    assert_eq!(following.status().reseeds, 0);
    drop(link);
    drop(r);
    disk.crash();
    RamMedia::new(&w.disk).atomic_replace(&name, &log)?;
    let r = open_replica(&w, &disk, &site)?;
    assert_eq!(r.resume()?, receipt);
    let (mut link, serving, following) = Link::registered(&w, &server, &client, &r)?;
    link.sync(&r)?;
    link.read(&w, &site, false)?;
    assert_eq!(serving.status().reseeds, 0);
    assert_eq!(following.status().reseeds, 0);
    Ok(())
}
