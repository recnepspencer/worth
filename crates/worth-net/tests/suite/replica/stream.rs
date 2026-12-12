use super::*;
use bank_program::{Attachment, Update};
use worth_query_host::{ReclaimLimits, Run};

#[test]
fn maintenance_keeps_a_connected_follower_one_write_behind() -> Test {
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
#[cfg_attr(debug_assertions, ignore = "release replication court")]
fn a_large_seed_and_attachment_can_cross_many_parts() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    attach(&w, 33)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    link.read(&w, &site, false)?;
    attach(&w, 34)?;
    w.balance(96)?;
    link.sync(&r)?;
    link.read(&w, &site, false)?;
    Ok(())
}

#[test]
fn interrupted_reseed_preserves_the_old_pin_until_replacement() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    Link::new(&w, &server, &client, &r)?.sync(&r)?;
    let base = r.status()?;
    let start = base.durable.ok_or("missing durable base")?.lsn();
    let mut states = Vec::new();
    let mut observe = |r: &ReadReplica<Bank>, op: &str| -> Test {
        let status = r.status()?;
        let ack = status.durable.ok_or("missing receipt")?.lsn() - start;
        let applied = status.applied.ok_or("missing root")?.lsn() - start;
        let local = status.incarnation.ok_or("missing incarnation")?
            - base.incarnation.ok_or("missing initial incarnation")?;
        states.push(format!(
            r#"    {{ "op": "{op}", "ack": {ack}, "applied": {applied}, "local": {local} }}"#
        ));
        Ok(())
    };
    for n in 1..=5 {
        w.balance(n)?;
        assert_eq!(w.home.checkpoint()?, start + u64::try_from(n)?);
        observe(&r, "checkpoint")?;
    }
    let mut link = Link::new(&w, &server, &client, &r)?;
    for _ in 0..24 {
        let request = link.request()?;
        link.send(&request)?;
        if r.status()?.reseed.is_some() {
            break;
        }
    }
    assert_eq!(
        r.status()?.reseed,
        Some(worth_query_host::ReseedReason::Retired)
    );
    observe(&r, "retired")?;
    let credit = link.request()?;
    assert!(!credit.is_empty());
    assert_eq!(r.status()?.main_head, base.main_head);
    observe(&r, "part")?;
    drop(link);
    drop(r);
    disk.crash();
    let r = open_replica(&w, &disk, &site)?;
    observe(&r, "restart")?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    observe(&r, "replace")?;
    link.read(&w, &site, false)?;
    let observed = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    assert_eq!(
        observed,
        include_str!("../../../../../proofs/quint/store/reseed.itf.json")
    );
    Ok(())
}

#[test]
fn registered_channels_cancel_and_drain_independently() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let east = site(&w, &server, &client)?;
    let ability = Operations::Replicate.ability();
    let west = ReplicaSite::new(
        [3; 32],
        [9; 32],
        1,
        ability,
        [7; 32],
        (&server.cert, &client.cert),
    )?;
    let g = w.home.governance();
    g.grant(&Grant::allow(
        g.grant_id(b"replicate west"),
        w.reader,
        Rights::of(&[ability]),
        west.target(HOME),
    ))?;
    let mut s = w.server(&server, &client, b"reader")?;
    let serving = s.serve_replica(east.clone())?;
    assert!(s.serve_replica(east.clone()).is_err());
    let other = s.serve_replica(west.clone())?;
    let mut connect = |site: &ReplicaSite| -> Test<_> {
        let replica = open_replica(&w, &RamDisk::new(), site)?;
        let mut c = Client::new(
            client.identity(&server)?,
            "localhost".try_into()?,
            s.verifying_key(),
        )?;
        let following = c.follow(&replica)?;
        let id = s.connect()?;
        let mut response = Vec::new();
        for _ in 0..32 {
            let mut request = Vec::new();
            assert!(c.step(&response, &mut request, now())?.is_empty());
            response.clear();
            assert_eq!(
                s.step(id, &request, Some(&mut response))?.consumed,
                request.len()
            );
            if replica.status()?.applied.is_some() && response.is_empty() {
                break;
            }
        }
        assert!(replica.status()?.applied.is_some());
        Ok((c, id, following))
    };
    let (first, id, following) = connect(&east)?;
    let (c, second, _) = connect(&west)?;
    assert!(serving.status().connected && other.status().connected);
    assert!(!serving.drain(Duration::ZERO)?);
    s.disconnect(id);
    assert!(serving.drain(Duration::ZERO)?);
    assert!(!following.drain(Duration::ZERO)?);
    drop(first);
    assert!(following.drain(Duration::ZERO)?);
    assert!(other.status().connected);
    let mut link = Link {
        s,
        c,
        id: second,
        response: Vec::new(),
    };
    link.read(&w, &west, false)
}

#[test]
#[cfg_attr(debug_assertions, ignore = "release replication court")]
fn compacted_follower_reopens_and_serves_the_next_group() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    for n in 1..=4097 {
        w.balance(n)?;
        if n % 256 == 0 {
            link.sync(&r)?;
            link.read(&w, &site, false)?;
        }
    }
    drop(link);
    drop(r);
    disk.crash();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    link.read(&w, &site, false)
}

#[test]
fn checkpoint_progress_does_not_depend_on_replica_credit() -> Test {
    let (send, done) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        drop(send.send(race_checkpoints().map_err(|error| error.to_string())));
    });
    done.recv_timeout(Duration::from_secs(30))??;
    worker.join().map_err(|_| "checkpoint worker failed")?;
    Ok(())
}

fn race_checkpoints() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    let before = r.status()?;
    w.balance(51)?;
    link.send(&[])?;
    assert!(!link.response.is_empty());
    // Leave the response unread until a checkpoint has returned. The
    // source must not hold the WAL loan across the network turn.
    w.home.checkpoint()?;
    assert_eq!(r.status()?, before);
    link.sync(&r)?;
    for n in 52..68 {
        w.balance(n)?;
        std::thread::scope(|scope| -> Test {
            let checkpoint = scope.spawn(|| w.home.checkpoint());
            link.sync(&r)?;
            checkpoint
                .join()
                .map_err(|_| "checkpoint worker failed")??;
            Ok(())
        })?;
    }
    assert_eq!(r.status()?.reseed, None);
    link.read(&w, &site, false)
}
