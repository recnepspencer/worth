//! Promises of the finished replica that fail on master de92caa072.
use super::*;
use bank_program::{Account, Attachment, Update};
use worth_query_host::{ReclaimLimits, ReseedReason, Run};

fn note(w: &World, n: i64) -> Test {
    w.home
        .session(w.author)?
        .act::<Update, _>(Run::Fresh, w.author, None, |d| d.set(w.row, Account::NOTE, n))?
        .executed()?;
    Ok(())
}

/// The same Home at the same LSN, with another history behind it, is what
/// a source restored from an earlier copy of its directory looks like.
fn after_a_source_rollback(later_writes: i64) -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let lost = World::new()?;
    let first = site(&lost, &server, &client)?;
    lost.balance(75)?;
    let r = open_replica(&lost, &RamDisk::new(), &first)?;
    let mut link = Link::new(&lost, &server, &client, &r)?;
    link.sync(&r)?;
    link.read(&lost, &first, false)?;
    drop(link);
    let restored = World::new()?;
    let second = site(&restored, &server, &client)?;
    restored.balance(99)?;
    for n in 0..later_writes {
        note(&restored, n)?;
    }
    let mut link = Link::new(&restored, &server, &client, &r)?;
    for _ in 0..64 {
        let Ok(request) = link.request() else { break };
        if link.send(&request).is_err() {
            break;
        }
    }
    if r.status()?.reseed.is_none() {
        link.read(&restored, &second, false)?;
    }
    assert_eq!(r.status()?.reseed, Some(ReseedReason::Diverged));
    Ok(())
}
#[test]
fn follower_of_a_lost_history_at_the_same_lsn_never_answers() -> Test {
    after_a_source_rollback(0)
}
#[test]
fn surviving_history_is_never_grafted_onto_a_lost_one() -> Test {
    after_a_source_rollback(3)
}

#[test]
fn maintenance_does_not_retire_a_connected_follower_one_write_behind() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    for n in 0..4 {
        w.balance(n)?;
        // What WorthNetDaemon runs every 60 seconds.
        w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::new(64, 4 * 1024 * 1024))?;
        link.sync(&r)?;
        assert_eq!(r.status()?.reseed, None, "after write {n}");
    }
    link.read(&w, &site, false)
}

fn attach(w: &World, mib: usize) -> Test {
    let s = w.home.session(w.author)?;
    let mut upload = s.blobs().writer()?;
    for n in 0..mib * 16 {
        upload.push(&[u8::try_from(n % 251)?; 65536])?;
    }
    let ticket = upload.commit()?;
    s.act::<Update, _>(Run::Fresh, w.author, None, |d| {
        d.in_scope(SCOPE);
        let row = d.insert(Attachment { file: None })?;
        d.attach_blob(row, Attachment::FILE, ticket)
    })?
    .executed()?;
    Ok(())
}
#[test]
fn home_larger_than_one_transfer_can_enroll_a_follower() -> Test {
    let w = World::new()?;
    let site = site(&w, &Keys::new()?, &Keys::new()?)?;
    attach(&w, 33)?;
    let source = w.home.replica_source(site)?;
    assert!(source.next(w.reader, &[])?.is_some());
    Ok(())
}
