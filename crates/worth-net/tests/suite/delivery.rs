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
        w.home.govern(|tx| tx.add_member(w.reader, group))?;
        let mut s = w.server(&server, &client, b"reader")?;
        let (id, mut c, _) = open(&mut s, &server, &client, None)?;
        c.credit(LIVE, 1)?;
        c.credit(2, 1)?;
        send(&mut c, &mut s, id)?;
        w.balance(87)?;
        s.blob_chunk(id, 2, b"queued")?;
        assert_eq!(s.step(id, &[], None)?.queued_frames, 2);
        s.wait(Some(Duration::ZERO))?;
        let g = w.home.governance();
        match reason {
            "assignment" => w
                .home
                .govern(|tx| tx.remove_member(w.reader, group))
                .map(|_| ())?,
            "read" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::grant_named(b"view"),
                    )
                })
                .map(|_| ())?,
            "enter" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::grant_named(b"enter"),
                    )
                })
                .map(|_| ())?,
            _ => g.deactivate_principal(w.reader)?,
        }
        assert!(s.wait(Some(Duration::ZERO))?);
        let p = s.step(id, &[], None)?;
        assert_eq!((p.queued_frames, p.queued_bytes), (1, 4));
        assert_eq!(w.home.census()?.total(), 0);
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
    assert_eq!(w.home.census()?.total(), 0);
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
        w.home.govern(|tx| tx.add_member(w.reader, group))?;
        let mut s = w.server(&server, &client, b"reader")?;
        let (id, mut c, _) = open(&mut s, &server, &client, None)?;
        c.credit(LIVE, 1)?;
        send(&mut c, &mut s, id)?;
        w.balance(61)?;
        assert!(s.step(id, &[], Some(&mut Partial(true)))?.wants_write);
        let g = w.home.governance();
        match reason {
            "read" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::grant_named(b"view"),
                    )
                })
                .map(|_| ())?,
            "enter" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::grant_named(b"enter"),
                    )
                })
                .map(|_| ())?,
            "suspend" => g.deactivate_principal(w.reader)?,
            "assignment" => w
                .home
                .govern(|tx| tx.remove_member(w.reader, group))
                .map(|_| ())?,
            _ => w.clock.advance(Duration::from_secs(30))?,
        }
        s.wait(Some(Duration::ZERO))?;
        let mut leaked = Vec::new();
        let result = s.step(id, &[], Some(&mut leaked));
        assert!(matches!(result, Err(Error::Unauthorized)), "{reason}");
        assert!(leaked.is_empty(), "{reason} leaked {} bytes", leaked.len());
        assert_eq!(w.home.census()?.total(), 0, "{reason}");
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

fn concurrent_transcript(server: &Keys, client: &Keys, hidden: bool) -> Test<Vec<Vec<u8>>> {
    use bank_program::{Account, BackedBy, Customer, Update};
    use worth_query_decl::{Ability, Rights, ScopeKey};
    use worth_query_host::{Grant, Run};
    let w = World::new()?;
    let scope = ScopeKey::__from_raw_storage(11);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"private"),
            w.author,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(scope),
        ))
    })?;
    let author = w.home.session(w.author)?;
    let ((left, right), _) = author
        .act::<Update, _>(Run::Fresh, w.author, None, |d| {
            d.in_scope(scope);
            let owner = d.insert(Customer { number: 9 })?;
            let mut insert = || {
                d.insert(Account {
                    owner,
                    region: 5,
                    balance: 22,
                    note: 0,
                    tax: 0,
                })
            };
            Ok((insert()?, insert()?))
        })?
        .executed()?;
    let mut s = w.server(server, client, b"reader")?;
    let (id, mut c, first) = open(&mut s, server, client, None)?;
    c.credit(LIVE, 12)?;
    send(&mut c, &mut s, id)?;
    let mut transcript = vec![WorthBin::encode(&first)?.to_vec()];
    for i in 0..12 {
        w.balance(80 + i)?;
        let mut out = Vec::new();
        std::thread::scope(|scope| -> Test {
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let writer = barrier.clone();
            let author = &author;
            let work = scope.spawn(move || -> Result<(), worth_query_host::Error> {
                writer.wait();
                if hidden {
                    author
                        .act::<Update, _>(Run::Fresh, w.author, None, |d| {
                            if i % 2 == 0 {
                                d.relate::<BackedBy>(left, right)
                            } else {
                                d.unrelate::<BackedBy>(left, right)
                            }
                        })?
                        .executed()?;
                }
                Ok(())
            });
            barrier.wait();
            s.step(id, &[], Some(&mut out))?;
            work.join().map_err(|_| "writer failed")??;
            Ok(())
        })?;
        // A moved posture defers this exact delivery until the next turn.
        if out.is_empty() {
            s.step(id, &[], Some(&mut out))?;
        }
        let frames = c.step(&out, &mut Vec::new(), now())?;
        let [frame @ WorthFrame::Delta { .. }] = frames.as_slice() else {
            return Err("lost live page during silent readoption".into());
        };
        transcript.push(WorthBin::encode(frame)?.to_vec());
    }
    Ok(transcript)
}

#[test]
fn hidden_relation_moves_during_evaluation_preserve_every_delivery_byte() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    assert_eq!(
        concurrent_transcript(&server, &client, false)?,
        concurrent_transcript(&server, &client, true)?
    );
    Ok(())
}

#[test]
fn renewal_replaces_the_credit_stalled_delta_and_survives_old_expiry() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    let old = c.lease_deadline().ok_or("missing lease")?;
    w.balance(73)?;
    let blocked = s.step(id, &[], None)?;
    assert_eq!(blocked.queued_frames, 1);
    assert!(!blocked.wants_write);
    w.clock.advance(Duration::from_secs(10))?;
    c.renew()?;
    let mut request = Vec::new();
    c.step(&[], &mut request, w.home.clock()?)?;
    let mut reply = Vec::new();
    assert!(s.step(id, &request, Some(&mut reply))?.wants_write);
    assert!(!s.step(id, &[], Some(&mut reply))?.wants_write);
    let frames = c.step(&reply, &mut Vec::new(), w.home.clock()?)?;
    assert!(c.lease_deadline().is_some_and(|new| new > old));
    let [WorthFrame::Reset {
        page: ProjectionValue::Page(rows),
        ..
    }, WorthFrame::Ack { .. }] = frames.as_slice()
    else {
        return Err("expected renewed reset and ack".into());
    };
    assert!(matches!(rows.as_slice(), [row] if row.fields.contains(&(2, Scalar::Int(73)))));
    w.clock.advance(Duration::from_secs(21))?;
    w.balance(74)?;
    c.credit(LIVE, 1)?;
    request.clear();
    assert!(c.step(&[], &mut request, w.home.clock()?)?.is_empty());
    reply.clear();
    s.step(id, &request, Some(&mut reply))?;
    assert!(matches!(
        c.step(&reply, &mut Vec::new(), w.home.clock()?)?.as_slice(),
        [WorthFrame::Delta { .. }]
    ));
    Ok(())
}

#[test]
fn a_smaller_blob_queue_preserves_the_live_slot() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w
        .server(&server, &client, b"reader")?
        .with_policy(NetPolicy {
            blob_chunks: 1,
            ..Default::default()
        })?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    s.blob_chunk(id, 2, b"first")?;
    assert!(matches!(s.blob_chunk(id, 2, b"second"), Err(Error::Busy)));
    c.credit(LIVE, 1)?;
    send(&mut c, &mut s, id)?;
    w.balance(87)?;
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Delta { .. }
    ));
    Ok(())
}

#[test]
fn queue_and_executor_overrides_must_preserve_bounded_admission() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let defaults = NetPolicy::default();
    for policy in [
        NetPolicy {
            blob_chunks: 7,
            ..defaults
        },
        NetPolicy {
            credited_streams: 17,
            ..defaults
        },
        NetPolicy {
            outstanding_jobs: std::num::NonZeroUsize::MIN,
            ..defaults
        },
    ] {
        assert!(matches!(
            w.server(&server, &client, b"reader")?.with_policy(policy),
            Err(Error::Configuration)
        ));
    }
    Ok(())
}
