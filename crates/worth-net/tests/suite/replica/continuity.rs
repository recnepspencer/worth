//! A failed row placement must leave the same shipping connection usable.
//! Lost checkpoint history, in contrast, requires a fresh base.
use super::*;
use bank_program::{Print, RatesHook};
use worth_query_host::Run;
use worth_query_ops::{OpsSessionExt, ReclaimLimits, ReseedReason};

fn decline(
    w: &World,
    link: &mut Link,
    r: &ReadReplica<Bank>,
    read: impl FnOnce() -> Result<bool, worth_query_host::Error> + Send,
    while_in_flight: impl FnOnce() -> Test,
) -> Test {
    let source = worth_query_ops::OpsHome::new(&w.home).replica_source(r.site().clone())?;
    std::thread::scope(|scope| -> Test {
        let (done, result) = std::sync::mpsc::sync_channel(1);
        scope.spawn(move || done.send(read()).is_ok());
        for _ in 0..250 {
            link.s.wait(Some(Duration::from_millis(20)))?;
            link.send(&[])?;
            if !link.response.is_empty() {
                break;
            }
            std::thread::yield_now();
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
    let text = "s".repeat(16384);
    let detail = worth_query_decl::Label::new(&text)?;
    let (row, _) = session
        .act(Run::fresh(Print {
            replace: None,
            detail: detail.clone(),
        }))?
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
    let mut upload = author.upload_blob()?;
    upload.push(b"temporary upload")?;
    let ticket = upload.commit()?;
    worth_query_host::BlobUpload::abort_staged(&author, ticket)?;
    let swept =
        worth_query_ops::OpsHome::new(&w.home).reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(swept.objects_removed, 1);
    let mut resumed = Link::new(&w, &server, &client, &r)?;
    resumed.sync(&r)?;
    let status = r.status()?;
    assert_eq!(status.applied, before);
    assert_eq!(status.reseed, Some(ReseedReason::Retired));
    drop(resumed);
    drop(r);
    assert_eq!(
        open_replica(&w, &disk, &site)?.status()?.reseed,
        Some(ReseedReason::Retired)
    );
    Ok(())
}

#[test]
fn route_retries_only_its_own_offer_and_empty_resume_resets_placement() -> Test {
    let w = World::new()?;
    let site = site(&w, &Keys::new()?, &Keys::new()?)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let source = worth_query_ops::OpsHome::new(&w.home).replica_source(site)?;
    let (_, base) = source.next(w.reader, &[])?.ok_or("no base")?;
    r.receive(&base)?;
    r.apply()?;
    let prior = r.resume()?;
    let first = source.connect(w.reader, [1; 32], || {})?;
    first.acknowledge(&source, &prior, None)?;
    w.balance(71)?;
    let (point, delta) = first.next(&source, &prior)?.ok_or("no delta")?;
    let replacement = source.connect(w.reader, [2; 32], || {})?;
    assert!(matches!(
        first.acknowledge(&source, &prior, None),
        Err(ref e) if e.code() == "STORE_REPLICA_ROLE"
    ));
    replacement.acknowledge(&source, &prior, None)?;
    assert_eq!(
        replacement.next(&source, &prior)?,
        Some((point, delta.clone()))
    );
    r.receive(&delta)?;
    r.apply()?;
    let end = r.resume()?;
    let recovered = source.connect(w.reader, [3; 32], || {})?;
    recovered.acknowledge(&source, &end, None)?;
    assert!(recovered.next(&source, &end)?.is_none());
    assert!(matches!(
        recovered.acknowledge(&source, &prior, None),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    assert!(matches!(
        recovered.next(&source, &end),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    let (reset, _) = source.next(w.reader, &[])?.ok_or("no reset")?;
    assert_eq!(reset.lsn(), point.lsn());
    assert_ne!(reset, point);
    assert!(!recovered.current()?);
    assert!(matches!(
        source.next(w.reader, &end),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    assert_eq!(w.home.session(w.author)?.replicated_row(w.row)?.balance, 71);
    assert_eq!(source.released_rows(), 0);
    Ok(())
}

#[test]
fn authenticated_other_history_at_the_tip_requires_explicit_reseed() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let old = World::new()?;
    let old_site = site(&old, &server, &client)?;
    old.balance(61)?;
    let r = open_replica(&old, &RamDisk::new(), &old_site)?;
    let (stale, base) = worth_query_ops::OpsHome::new(&old.home)
        .replica_source(old_site)?
        .next(old.reader, &[])?
        .ok_or("old base")?;
    r.receive(&base)?;
    r.apply()?;
    let resume = r.resume()?;
    let w = World::new()?;
    let source =
        worth_query_ops::OpsHome::new(&w.home).replica_source(site(&w, &server, &client)?)?;
    w.balance(92)?;
    assert!(matches!(
        source.next(w.reader, &resume),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    let (local, _) = source.next(w.reader, &[])?.ok_or("new base")?;
    assert_eq!(stale.lsn(), local.lsn());
    assert_eq!(stale.epoch(), local.epoch());
    assert_ne!(stale.prefix_digest(), local.prefix_digest());
    let route = source.connect(w.reader, [1; 32], || {})?;
    let mut forged = resume.clone();
    *forged.first_mut().ok_or("missing token")? ^= 1;
    assert!(matches!(
        route.acknowledge(&source, &forged, None),
        Err(ref e) if e.code() == "STORE_REPLICA_ROLE"
    ));
    assert!(matches!(
        route.acknowledge(&source, &resume, None),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    drop(route);
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    assert_eq!(r.status()?.applied, Some(stale));
    assert_eq!(r.status()?.reseed, Some(ReseedReason::Retired));
    assert_eq!(w.home.session(w.author)?.replicated_row(w.row)?.balance, 92);
    assert_eq!(source.released_rows(), 0);
    Ok(())
}

#[test]
fn replaced_route_discards_a_valid_reply_and_reopens_the_local_view() -> Test {
    // Exercise replacement alone as well as a move since the grant.
    replace_during_read(None)?;
    replace_during_read(Some(99))
}

fn replace_during_read(update: Option<i64>) -> Test {
    let w = World::new()?;
    let site = site(&w, &Keys::new()?, &Keys::new()?)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let source = worth_query_ops::OpsHome::new(&w.home).replica_source(site.clone())?;
    let (_, base) = source.next(w.reader, &[])?.ok_or("no base")?;
    r.receive(&base)?;
    r.apply()?;
    let client = r.challenge()?;
    let server = site.challenge()?;
    let connection = ReplicaSite::connection(source.channel(), client, server);
    r.connected(client, server)?;
    let (wake, wait) = std::sync::mpsc::channel();
    let route = source.connect(w.reader, connection, move || {
        wake.send(()).ok().unwrap_or_default();
    })?;
    route.acknowledge(&source, &r.resume()?, None)?;
    let clerk = w.home.session(w.author)?;
    std::thread::scope(|scope| -> Test {
        let read = scope.spawn(|| clerk.replicated_row(w.row));
        wait.recv_timeout(Duration::from_secs(1))?;
        let answer = r.respond(&route.take_request()?.ok_or("missing request")?)?;
        // Replacement cancels the waiter immediately. Publish before that
        // wake so a local reopen must already see the new balance.
        if let Some(balance) = update {
            w.balance(balance)?;
        }
        let _replacement = source.connect(w.reader, [3; 32], || {})?;
        assert!(!route.current()?);
        route.answer(&answer)?;
        assert_eq!(
            read.join().map_err(|_| "reader panicked")??.balance,
            update.unwrap_or(50)
        );
        assert_eq!(source.released_rows(), 0);
        Ok(())
    })
}

#[test]
fn reopening_or_evicting_a_binding_loses_even_an_authentic_tip_receipt() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let w = World::new()?;
    let site = site(&w, &server, &client)?;
    let initialize = |disk: &RamDisk| -> Test<_> {
        let (home, _) = worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(disk), config(&w))
            .provide(RatesHook::default())
            .open()?;
        let reader = home.govern(|tx| tx.set_principal(b"reader", true))?.0;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"enter"),
                reader,
                Rights::of(&[worth_query_decl::Ability::Enter]),
                worth_query_host::GrantTarget::Branch(worth_query_host::MAIN),
            ))
        })?;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"replicate"),
                reader,
                Rights::of(&[Operations::Replicate.ability()]),
                site.target(HOME),
            ))
        })?;
        Ok((home, reader))
    };
    let disk = RamDisk::new();
    let (home, reader) = initialize(&disk)?;
    let follower = open_replica(&w, &RamDisk::new(), &site)?;
    let source = worth_query_ops::OpsHome::new(&home).replica_source(site.clone())?;
    let (_, base) = source.next(reader, &[])?.ok_or("seed")?;
    follower.receive(&base)?;
    follower.apply()?;
    let resume = follower.resume()?;
    let route = source.connect(reader, [1; 32], || {})?;
    route.acknowledge(&source, &resume, None)?;
    let other = ReplicaSite::new(
        [3; 32],
        [4; 32],
        2,
        Operations::Replicate.ability(),
        [5; 32],
        (&server.cert, &client.cert),
    )?;
    let evict = worth_query_ops::OpsHome::new(&home)
        .replica_source(other)?
        .connect(reader, [2; 32], || {})?;
    assert!(!route.current()?);
    drop(evict);
    assert!(matches!(
        source.next(reader, &resume),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    drop(route);
    home.close()?;
    drop(home);
    let (home, _) = worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(&disk), config(&w))
        .provide(RatesHook::default())
        .open()?;
    let reopened = worth_query_ops::OpsHome::new(&home).replica_source(site.clone())?;
    assert!(matches!(
        reopened.next(reader, &resume),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    let (tip, _) = reopened.next(reader, &[])?.ok_or("reopened base")?;

    // A first-open source with one more write occupies the same LSN as
    // the recovered incarnation and issues an authentic, older-epoch token.
    let (twin, actor) = initialize(&RamDisk::new())?;
    twin.govern(|tx| tx.set_principal(b"extra", true))?;
    let (old, bytes) = worth_query_ops::OpsHome::new(&twin)
        .replica_source(site.clone())?
        .next(actor, &[])?
        .ok_or("twin base")?;
    assert_eq!(old.lsn(), tip.lsn());
    assert_ne!(old.epoch(), tip.epoch());
    let stale = open_replica(&w, &RamDisk::new(), &site)?;
    stale.receive(&bytes)?;
    stale.apply()?;
    let active = reopened.connect(reader, [3; 32], || {})?;
    assert!(matches!(
        active.acknowledge(&reopened, &stale.resume()?, None),
        Err(ref e) if e.code() == "STORE_OUTSIDE_COVERAGE"
    ));
    assert_eq!(reopened.released_rows(), 0);
    Ok(())
}
