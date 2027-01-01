use super::bank::*;
use std::time::Duration;
use worth_net::*;
use worth_query_host::{GrantTarget, MAIN};

fn transcript(server: &Keys, client: &Keys, hidden: bool) -> Test<Vec<Vec<u8>>> {
    let w = World::new()?;
    let mut s = w.server(server, client, b"reader")?;
    let (id, mut c, reset) = open(&mut s, server, client, None)?;
    let WorthFrame::Reset {
        page: ProjectionValue::Page(rows),
        ..
    } = &reset
    else {
        return Err("missing page".into());
    };
    let [account] = rows.as_slice() else {
        return Err("expected one row".into());
    };
    assert_eq!(
        account.fields,
        [(1, Scalar::Int(4)), (2, Scalar::Int(50)), (4, Scalar::Null)]
    );
    c.credit(LIVE, 3)?;
    send(&mut c, &mut s, id)?;
    if hidden {
        w.hidden()?;
    }
    let mut quiet = Vec::new();
    s.step(id, &[], Some(&mut quiet))?;
    assert!(quiet.is_empty());
    w.balance(73)?;
    assert!(s.wait(Some(Duration::ZERO))?);
    let update = read(&mut c, &mut s, id)?;
    let WorthFrame::Delta { changes, .. } = &update else {
        return Err("expected delta".into());
    };
    assert_eq!(
        changes,
        &[ProjectionValue::Update(ProjectedRow {
            id: account.id,
            fields: vec![(2, Scalar::Int(73))]
        })]
    );
    let new = insert(&w.home, w.author, 13)?;
    let enter = read(&mut c, &mut s, id)?;
    let WorthFrame::Delta { changes, .. } = &enter else {
        return Err("expected enter".into());
    };
    let [ProjectionValue::Enter { row, .. }] = changes.as_slice() else {
        return Err("expected a single enter".into());
    };
    assert!(row.fields.contains(&(2, Scalar::Int(13))));
    w.remove(new)?;
    let leave = read(&mut c, &mut s, id)?;
    assert!(
        matches!(&leave,WorthFrame::Delta{changes,..} if changes==&[ProjectionValue::Leave(row.id)])
    );
    assert_eq!(c.sequence(), Some(4));
    // WorthBin rejects any non-canonical plaintext. Re-encoding therefore
    // reproduces the entire observed frame, including the signed cursor.
    [reset, update, enter, leave]
        .iter()
        .map(|frame| Ok(WorthBin::encode(frame)?.to_vec()))
        .collect()
}
#[test]
fn hidden_commits_preserve_every_disclosed_byte_and_sparse_patch() -> Test {
    let (s, c) = (Keys::new()?, Keys::new()?);
    assert_eq!(transcript(&s, &c, true)?, transcript(&s, &c, false)?);
    Ok(())
}

#[test]
fn exhausted_live_credit_coalesces_to_one_current_reset_then_resumes_deltas() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    let (fast, mut other, _) = open(&mut s, &server, &client, None)?;
    other.credit(LIVE, 1)?;
    send(&mut other, &mut s, fast)?;
    for n in 60..80 {
        w.balance(n)?;
        let p = s.step(id, &[], None)?;
        assert_eq!(p.queued_frames, 1);
        assert!(p.queued_bytes <= MAX_FRAME_BYTES && !p.wants_write);
    }
    assert!(matches!(
        read(&mut other, &mut s, fast)?,
        WorthFrame::Delta { .. }
    ));
    assert_eq!(c.sequence(), Some(1));
    c.credit(LIVE, 2)?;
    send(&mut c, &mut s, id)?;
    let WorthFrame::Reset {
        page: ProjectionValue::Page(rows),
        ..
    } = read(&mut c, &mut s, id)?
    else {
        return Err("expected reset".into());
    };
    assert!(rows
        .first()
        .is_some_and(|r| r.fields.contains(&(2, Scalar::Int(79)))));
    w.balance(81)?;
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Delta { .. }
    ));
    Ok(())
}

#[test]
fn full_blob_window_cannot_block_deltas_acks_or_separately_credited_streams() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    assert!(matches!(
        s.blob_chunk(id, 2, &[0; MAX_FRAME_BYTES - 7]),
        Err(Error::TooLarge)
    ));
    s.blob_chunk(id, 2, b"no credit")?;
    for _ in 0..5 {
        s.blob_chunk(id, 3, &[9; MAX_FRAME_BYTES - 8])?;
    }
    assert!(matches!(s.blob_chunk(id, 3, b"excess"), Err(Error::Busy)));
    c.credit(3, 1)?;
    c.credit(LIVE, 1)?;
    send(&mut c, &mut s, id)?;
    w.balance(57)?;
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Delta { .. }
    ));
    c.renew()?;
    send(&mut c, &mut s, id)?;
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::UpToDate { .. }
    ));
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Ack {
            stream: LIVE,
            sequence: 2
        }
    ));
    let WorthFrame::BlobChunk(chunk) = read(&mut c, &mut s, id)? else {
        return Err("expected credited blob".into());
    };
    assert_eq!(chunk.get(..4), Some(3u32.to_be_bytes().as_slice()));
    assert_eq!(chunk.len() + 4, MAX_FRAME_BYTES);
    assert!(!s.step(id, &[], None)?.wants_write);
    Ok(())
}

#[test]
fn permission_loss_purges_the_backlog_before_the_terminal_record() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    for reason in ["read", "enter", "suspend", "assignment"] {
        let w = World::new()?;
        let group = w.home.govern(|tx| tx.set_principal(b"team", true))?.0;
        w.home.govern(|tx| tx.set_member(w.reader, group, true))?;
        let mut s = w.server(&server, &client, b"reader")?;
        let (id, mut c, _) = open(&mut s, &server, &client, None)?;
        c.credit(LIVE, 1)?;
        c.credit(2, 1)?;
        send(&mut c, &mut s, id)?;
        w.balance(87)?;
        s.blob_chunk(id, 2, b"queued")?;
        assert_eq!(s.step(id, &[], None)?.queued_frames, 2);
        s.wait(Some(Duration::ZERO))?;
        let g = worth_query_ops::OpsHome::new(&w.home).governance();
        match reason {
            "assignment" => w
                .home
                .govern(|tx| tx.set_member(w.reader, group, false))
                .map(|_| ())?,
            "read" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::Home::<bank_program::Bank>::role_grant::<
                            bank_program::Clerk,
                        >(w.reader, "Account"),
                    )
                })
                .map(|_| ())?,
            "enter" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::Home::<bank_program::Bank>::role_grant::<
                            bank_program::Clerk,
                        >(w.reader, "main"),
                    )
                })
                .map(|_| ())?,
            _ => g.deactivate_principal(w.reader)?,
        }
        assert!(s.wait(Some(Duration::ZERO))?);
        let p = s.step(id, &[], None)?;
        assert_eq!((p.queued_frames, p.queued_bytes), (1, 4));
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
        assert_eq!(
            read(&mut c, &mut s, id)?,
            if reason == "assignment" {
                WorthFrame::Withdraw
            } else {
                WorthFrame::Revoked
            }
        );
        assert!(s.step(id, &[], None).is_err());
        assert_eq!(c.lease_deadline(), None);
    }
    Ok(())
}

#[test]
fn expired_lease_withdraws_even_if_the_connection_is_silent() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    let deadline = c.lease_deadline().ok_or("missing lease")?;
    assert_eq!(deadline.unix_micros(), 30_000_100);
    assert_eq!(
        c.step(&[], &mut Vec::new(), deadline)?,
        [WorthFrame::Withdraw]
    );
    let (id2, mut c2, _) = open(&mut s, &server, &client, None)?;
    s.disconnect(id);
    w.clock.advance(Duration::from_secs(30))?;
    assert_eq!(read(&mut c2, &mut s, id2)?, WorthFrame::Withdraw);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

// Every authority loss, including a silent lease expiry, aborts a record
// that the socket accepted only in part. No further byte reaches the peer.
#[test]
fn authority_loss_mid_record_aborts_instead_of_finishing_stale_ciphertext() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    for reason in ["read", "enter", "suspend", "assignment", "expiry"] {
        let w = World::new()?;
        let group = w.home.govern(|tx| tx.set_principal(b"team", true))?.0;
        w.home.govern(|tx| tx.set_member(w.reader, group, true))?;
        let mut s = w.server(&server, &client, b"reader")?;
        let (id, mut c, _) = open(&mut s, &server, &client, None)?;
        c.credit(LIVE, 1)?;
        send(&mut c, &mut s, id)?;
        w.balance(61)?;
        assert!(s.step(id, &[], Some(&mut Partial(true)))?.wants_write);
        let g = worth_query_ops::OpsHome::new(&w.home).governance();
        match reason {
            "read" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::Home::<bank_program::Bank>::role_grant::<
                            bank_program::Clerk,
                        >(w.reader, "Account"),
                    )
                })
                .map(|_| ())?,
            "enter" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::Home::<bank_program::Bank>::role_grant::<
                            bank_program::Clerk,
                        >(w.reader, "main"),
                    )
                })
                .map(|_| ())?,
            "suspend" => g.deactivate_principal(w.reader)?,
            "assignment" => w
                .home
                .govern(|tx| tx.set_member(w.reader, group, false))
                .map(|_| ())?,
            _ => w.clock.advance(Duration::from_secs(30))?,
        }
        s.wait(Some(Duration::ZERO))?;
        let mut leaked = Vec::new();
        let result = s.step(id, &[], Some(&mut leaked));
        assert!(matches!(result, Err(Error::Unauthorized)), "{reason}");
        assert!(leaked.is_empty(), "{reason} leaked {} bytes", leaked.len());
        assert_eq!(
            worth_query_ops::OpsHome::new(&w.home).census()?.total(),
            0,
            "{reason}"
        );
    }
    Ok(())
}

struct Partial(bool);
// Accepts one byte, then reports a full socket buffer.
impl std::io::Write for Partial {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        if std::mem::take(&mut self.0) {
            Ok(1)
        } else {
            Err(std::io::ErrorKind::WouldBlock.into())
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

mod renewal;
