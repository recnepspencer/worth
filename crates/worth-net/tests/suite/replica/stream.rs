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
