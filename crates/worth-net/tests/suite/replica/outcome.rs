//! A signed resume receipt survives a rollback of the source directory.
use super::*;
use bank_program::{Account, Update};
use worth_query_host::{Error, Media, ReseedReason, Run};

fn note(w: &World, n: i64) -> Test {
    w.home
        .session(w.author)?
        .act::<Update, _>(Run::Fresh, w.author, None, |d| {
            d.set(w.row, Account::NOTE, n)
        })?
        .executed()?;
    Ok(())
}

fn reopen(w: &World, disk: RamDisk) -> Test<World> {
    let (home, _) = Home::<Bank>::builder(RamMedia::new(&disk), config(w))
        .on_schedule::<Update>(|_, _| Ok(()))
        .open()?;
    Ok(World {
        home,
        disk,
        clock: w.clock.clone(),
        author: w.author,
        reader: w.reader,
        row: w.row,
    })
}

// Copy the actual directory before the source forks. Both cold opens issue
// the same epoch, so even comparing (LSN, epoch) would accept the wrong row.
fn copy_directory(from: &RamDisk, to: &RamMedia, dir: &str) -> Test {
    for child in RamMedia::new(from).list(dir)? {
        let name = if dir.is_empty() {
            child
        } else {
            format!("{dir}/{child}")
        };
        if let Some(bytes) = from.contents(&name) {
            to.atomic_replace(&name, &bytes)?;
        } else {
            copy_directory(from, to, &name)?;
        }
    }
    Ok(())
}

fn rollback(distance: i64, checkpoint: bool, restart_source: bool, restart_target: bool) -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let initial = World::new()?;
    let site_config = site(&initial, &server, &client)?;
    let (lost, restored) = if restart_source {
        let saved = RamDisk::new();
        copy_directory(&initial.disk, &RamMedia::new(&saved), "")?;
        initial.disk.crash();
        (
            reopen(&initial, initial.disk.clone())?,
            reopen(&initial, saved)?,
        )
    } else {
        let other = World::new()?;
        site(&other, &server, &client)?;
        (initial, other)
    };
    let disk = RamDisk::new();
    let r = open_replica(&lost, &disk, &site_config)?;
    let mut original = Link::new(&lost, &server, &client, &r)?;
    if restart_source {
        original.sync(&r)?; // This follower loses an extension, not its base.
    }
    lost.balance(75)?;
    for n in distance..0 {
        note(&lost, n)?;
    }
    original.sync(&r)?;
    original.read(&lost, &site_config, false)?;
    drop(original);
    let prior = r.status()?.applied.ok_or("missing follower point")?;
    let r = if restart_target {
        drop(r);
        disk.crash();
        open_replica(&restored, &disk, &site_config)?
    } else {
        r
    };
    restored.balance(99)?;
    if checkpoint {
        restored.home.checkpoint()?;
    }
    for n in 0..distance {
        note(&restored, 50 + n)?;
    }
    let source = restored.home.replica_source(site_config.clone())?;
    let receipt = r.resume()?;
    let mut link = Link::new(&restored, &server, &client, &r)?;
    link.sync(&r)?;
    let reason = Some(ReseedReason::Diverged);
    assert_eq!(source.reseed_reason()?, reason);
    let status = r.status()?;
    assert_eq!(status.reseed, reason);
    assert_eq!(status.applied, Some(prior));
    assert_eq!(status.durable, Some(prior));
    assert!(matches!(
        source.next(restored.reader, &receipt),
        Err(Error::ArchiveDiverged)
    ));
    let clerk = restored.home.session(restored.author)?;
    let local = clerk.pin()?.view(restored.row)?;
    let answer = clerk.replicated_row(restored.row)?;
    assert_eq!((answer.balance, answer.note), (99, local.note));
    assert_eq!(link.c.replica_executions(), 0);
    assert_eq!(source.released_rows(), 0);

    // Verify the actual positions after exercising reconnect without forcing
    // a checkpoint on the uncheckpointed paths.
    let tip = source
        .next(restored.reader, &[])?
        .ok_or("missing source cut")?
        .point();
    assert_eq!(
        tip.lsn(),
        prior
            .lsn()
            .checked_add_signed(distance)
            .ok_or("bad offset")?
    );
    assert_eq!(tip.epoch(), prior.epoch());
    assert_ne!(tip.prefix_digest(), prior.prefix_digest());
    if distance == 0 && !checkpoint && !restart_source && !restart_target {
        let observed = format!(
            r#"    {{ "op": "rollback", "executed": {}, "released": {}, "diverged": {} }}"#,
            link.c.replica_executions(),
            source.released_rows(),
            status.reseed == reason
        );
        trace(
            "host/rollback",
            &[observed],
            include_str!("../../../../../proofs/quint/host/rollback.itf.json"),
        )?;
    }
    restored.remove(restored.row)?;
    assert!(
        matches!(clerk.replicated_row(restored.row), Err(Error::NotFound(row)) if row == restored.row.id())
    );
    drop(link);
    drop(r);
    disk.crash();
    let quarantined = open_replica(&restored, &disk, &site_config)?;
    assert_eq!(quarantined.status()?.reseed, reason);
    assert!(quarantined.resume().is_err());
    if restart_source && restart_target && checkpoint {
        restored.disk.crash();
        let restarted = reopen(&restored, restored.disk.clone())?;
        let source = restarted.home.replica_source(site_config)?;
        assert_eq!(source.reseed_reason()?, None);
        Link::new(&restarted, &server, &client, &quarantined)?.sync(&quarantined)?;
        assert_eq!(source.reseed_reason()?, reason);
    }
    Ok(())
}

fn rollback_cases(distance: i64) -> Test {
    for checkpoint in [false, true] {
        for source in [false, true] {
            for target in [false, true] {
                rollback(distance, checkpoint, source, target)?;
            }
        }
    }
    Ok(())
}

#[test]
fn follower_of_a_lost_history_at_the_same_lsn_never_answers() -> Test {
    rollback_cases(0)
}
#[test]
fn surviving_history_is_never_grafted_onto_a_lost_one() -> Test {
    rollback_cases(3)
}
#[test]
fn a_follower_ahead_of_the_restored_source_is_quarantined() -> Test {
    rollback_cases(-1)
}

#[test]
fn matching_prefix_survives_checkpoint_and_both_cold_opens() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let w = World::new()?;
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    w.balance(74)?;
    link.sync(&r)?;
    w.home.checkpoint()?;
    note(&w, 51)?;
    link.sync(&r)?;
    drop(link);
    drop(r);
    w.disk.crash();
    disk.crash();
    let w = reopen(&w, w.disk.clone())?;
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    link.read(&w, &site, false)?;
    assert_eq!(r.status()?.reseed, None);
    Ok(())
}
