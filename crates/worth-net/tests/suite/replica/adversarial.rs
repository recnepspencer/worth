use super::*;
use bank_program::{BankOp, Update};
use worth_net::{WorthBin, WorthFrame, LIVE, MAX_FRAME_BYTES};
use worth_query_decl::BoundedVec;
use worth_query_host::Run;
use worth_query_ops::OpsSessionExt;

#[test]
fn partial_duplicate_and_old_connection_data_never_advance_the_pin() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    let base = r.status()?;
    w.balance(76)?;
    link.send(&[])?;
    let ciphertext = std::mem::take(&mut link.response);
    let (prefix, tail) = ciphertext.split_at(ciphertext.len() - 1);
    let mut ack = Vec::new();
    assert!(link.c.step(prefix, &mut ack, now())?.is_empty());
    assert!(ack.is_empty());
    assert_eq!(r.status()?, base);
    link.c.step(tail, &mut ack, now())?;
    assert!(!ack.is_empty());
    let next = r.status()?;
    assert_ne!(base.applied, next.applied);
    assert!(link.c.step(&ciphertext, &mut Vec::new(), now()).is_err());
    assert_eq!(r.status()?, next);
    // Lose the ACK. The next channel resumes the persisted receipt.
    drop(link);
    let mut fresh = Link::new(&w, &server, &client, &r)?;
    fresh.sync(&r)?;
    fresh.read(&w, &site, false)?;
    assert!(fresh.c.step(&ciphertext, &mut Vec::new(), now()).is_err());
    assert_eq!(r.status()?, next);
    Ok(())
}

#[test]
fn swapped_cert_generation_and_release_do_not_admit_a_session() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    for (s, c) in [(&Keys::new()?, &client), (&server, &Keys::new()?)] {
        let mut link = Link::new(&w, s, c, &r)?;
        assert!(link.sync(&r).is_err());
        assert_eq!(r.status()?.received, None);
    }
    drop(r);
    for (release, generation) in [([9; 32], 1), ([3; 32], 2)] {
        let other = ReplicaSite::new(
            release,
            [4; 32],
            generation,
            Operations::Replicate.ability(),
            [5; 32],
            (&server.cert, &client.cert),
        )?;
        assert!(open_replica(&w, &disk, &other).is_err());
    }
    Ok(())
}

#[test]
fn queued_replication_is_bounded_and_control_preempts_data() -> Test {
    for revoke in [true, false] {
        let w = World::new()?;
        let (server, client) = (Keys::new()?, Keys::new()?);
        let site = site(&w, &server, &client)?;
        let disk = RamDisk::new();
        let r = open_replica(&w, &disk, &site)?;
        let mut link = Link::new(&w, &server, &client, &r)?;
        link.sync(&r)?;
        bank_recovery::changes(&w)?;
        // Stop while a multi-fragment dependency is in progress. Give
        // credit for the next chunk but park its socket before encryption.
        for _ in 0..64 {
            let request = link.request()?;
            link.send(&request)?;
            if link.response.len() > MAX_FRAME_BYTES / 2 {
                break;
            }
        }
        assert!(link.response.len() > MAX_FRAME_BYTES / 2);
        let base = r.status()?;
        let credit = link.request()?;
        assert_eq!(r.status()?, base);
        assert!(link.s.step(link.id, &credit, None)?.queued_bytes > MAX_FRAME_BYTES / 2);
        for _ in 0..5 {
            let p = link.s.step(link.id, &[], None)?;
            assert_eq!(p.queued_frames, 1);
            assert!(p.queued_bytes <= MAX_FRAME_BYTES);
        }
        worth_query_ops::OpsHome::new(&w.home).checkpoint()?;
        if revoke {
            worth_query_ops::OpsHome::new(&w.home)
                .governance()
                .deactivate_principal(w.reader)?;
        } else {
            w.clock.advance(Duration::from_secs(31))?;
        }
        link.send(&[])?;
        let frames = link.c.step(&link.response, &mut Vec::new(), now())?;
        assert_eq!(
            frames,
            vec![if revoke {
                WorthFrame::Revoked
            } else {
                WorthFrame::Withdraw
            }]
        );
        assert_eq!(r.status()?, base);
    }
    Ok(())
}

#[test]
fn grant_is_single_use_and_discarded_on_expiry_or_source_close() -> Test {
    for close in [false, true] {
        let w = World::new()?;
        let site = site(&w, &Keys::new()?, &Keys::new()?)?;
        let r = open_replica(&w, &RamDisk::new(), &site)?;
        let source = worth_query_ops::OpsHome::new(&w.home).replica_source(site.clone())?;
        let (point, base) = source.next(w.reader, &[])?.ok_or("no base")?;
        r.receive(&base)?;
        r.apply()?;
        let client = r.challenge()?;
        let server = site.challenge()?;
        let connection = ReplicaSite::connection(source.channel(), client, server);
        r.connected(client, server)?;
        let (wake, wait) = std::sync::mpsc::channel();
        let route = source.connect(w.reader, connection, move || {
            wake.send(()).ok().unwrap_or_default()
        })?;
        let mut forged = r.resume()?;
        *forged.last_mut().ok_or("missing receipt")? ^= 1;
        assert!(route.acknowledge(&source, &forged, Some(point)).is_err());
        route.acknowledge(&source, &r.resume()?, Some(point))?;
        let clerk = w.home.session(w.author)?;
        std::thread::scope(|scope| -> Test {
            let pending = scope.spawn(|| clerk.replicated_row(w.row));
            wait.recv_timeout(Duration::from_secs(1))?;
            let request = route.take_request()?.ok_or("no request")?;
            let answer = r.respond(&request)?;
            assert!(r.respond(&request).is_err());
            assert!(r.connected(client, server).is_err());
            if close {
                assert!(w.home.close().is_err());
            } else {
                w.clock.advance(Duration::from_secs(3))?;
            }
            route.answer(&answer)?;
            let result = pending.join().map_err(|_| "reader panicked")?;
            if close {
                assert!(result.is_err());
            } else {
                assert_eq!(result?.balance, 50);
            }
            assert_eq!(source.released_rows(), 0);
            Ok(())
        })?;
    }
    Ok(())
}

fn twin(server: &Keys, client: &Keys, hidden: bool) -> Test<Vec<Vec<u8>>> {
    let w = World::new()?;
    let site = site(&w, server, client)?;
    let r = open_replica(&w, &RamDisk::new(), &site)?;
    let mut link = Link::new(&w, server, client, &r)?;
    link.sync(&r)?;
    let (id, mut c, reset) = open(&mut link.s, server, client, None)?;
    c.credit(LIVE, 2)?;
    send(&mut c, &mut link.s, id)?;
    if hidden {
        w.home
            .session(w.author)?
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::SetTax {
                    account: w.row,
                    tax: 12345,
                }])?,
            }))?
            .executed()?;
    }
    link.sync(&r)?;
    link.read(&w, &site, false)?;
    let mut quiet = Vec::new();
    link.s.step(id, &[], Some(&mut quiet))?;
    assert!(quiet.is_empty());
    assert_eq!(c.sequence(), Some(1));
    w.balance(93)?;
    assert!(link.s.wait(Some(Duration::ZERO))?);
    let delta = read(&mut c, &mut link.s, id)?;
    assert_eq!(c.sequence(), Some(2));
    [reset, delta]
        .iter()
        .map(|f| Ok(WorthBin::encode(f)?.to_vec()))
        .collect()
}
#[test]
fn hidden_number_and_absent_edit_preserve_disclosed_rows_wakes_and_cursors() -> Test {
    let (s, c) = (Keys::new()?, Keys::new()?);
    assert_eq!(twin(&s, &c, true)?, twin(&s, &c, false)?);
    Ok(())
}
