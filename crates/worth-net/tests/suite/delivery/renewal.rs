use super::*;

fn concurrent_transcript(server: &Keys, client: &Keys, hidden: bool) -> Test<Vec<Vec<u8>>> {
    use bank_program::{Account, BankOp, BoundedString, EntityRef, Update};
    use worth_query_decl::{Ability, BoundedVec, Rights, ScopeKey};
    use worth_query_host::{Grant, Run};
    let w = World::new()?;
    let scope = ScopeKey::named("private");
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"private"),
            w.author,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(scope),
        ))
    })?;
    let author = w.home.session(w.author)?;
    let owner = EntityRef::new(
        author
            .act(Run::fresh(Update {
                scope: Some(BoundedString::new("private")?),
                ops: BoundedVec::new(vec![BankOp::InsertCustomer { number: 9 }])?,
            }))?
            .executed()?
            .0
            .into_iter()
            .next()
            .ok_or("missing customer")?,
    )?;
    let accts = author
        .act(Run::fresh(Update {
            scope: Some(BoundedString::new("private")?),
            ops: BoundedVec::new(vec![
                BankOp::InsertAccount {
                    owner,
                    region: 5,
                    balance: 22,
                    note: 0,
                    tax: 0,
                },
                BankOp::InsertAccount {
                    owner,
                    region: 5,
                    balance: 22,
                    note: 0,
                    tax: 0,
                },
            ])?,
        }))?
        .executed()?
        .0;
    let [left_id, right_id]: [_; 2] = accts.try_into().map_err(|_| "expected 2 accounts")?;
    let (left, right) = (
        EntityRef::<Account>::new(left_id)?,
        EntityRef::<Account>::new(right_id)?,
    );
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
                    let op = if i % 2 == 0 {
                        BankOp::RelateBackedBy {
                            from: left,
                            to: right,
                        }
                    } else {
                        BankOp::UnrelateBackedBy {
                            from: left,
                            to: right,
                        }
                    };
                    author
                        .act(Run::fresh(Update {
                            scope: None,
                            ops: BoundedVec::new(vec![op])?,
                        }))?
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
