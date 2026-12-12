//! Damage on the source's own disk says nothing about the follower's history.
use super::*;
use worth_query_host::{Media, ReseedReason};

/// Write one frame, then rot its last payload byte on the source before it ships.
fn rot_last_frame(w: &World) -> Test {
    w.balance(75)?;
    let segment = RamMedia::new(&w.disk)
        .list("wal")?
        .pop()
        .ok_or("no segment")?;
    let name = format!("wal/{segment}");
    let bytes = w.disk.contents(&name).ok_or("no bytes")?;
    let last = bytes.last().ok_or("empty segment")?;
    assert!(w.disk.corrupt(&name, bytes.len() - 1, &[last ^ 1]));
    Ok(())
}

#[test]
fn a_damaged_source_frame_never_quarantines_a_matching_follower() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let w = World::new()?;
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    let source = w.home.replica_source(site.clone())?;
    let receipt = r.resume()?;
    assert!(source.next(w.reader, &receipt)?.is_none(), "caught up");
    rot_last_frame(&w)?;
    // The source still confirms the follower's whole prefix. Only its own
    // next frame is unreadable, so shipping may stop but nobody diverged.
    for _ in 0..16 {
        let Ok(request) = link.request() else { break };
        if link.send(&request).is_err() {
            break;
        }
    }
    assert_ne!(source.reseed_reason()?, Some(ReseedReason::Diverged));
    assert_eq!(r.status()?.reseed, None);
    drop(link);
    drop(r);
    assert_eq!(open_replica(&w, &disk, &site)?.status()?.reseed, None);
    Ok(())
}
