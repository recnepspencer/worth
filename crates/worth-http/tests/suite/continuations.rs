use super::bank::*;
use serde_json::json;
use std::{
    io::{self, Write},
    time::Duration,
};
use worth_http::*;
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget, Pace, Run};
use worth_query_ops::PinnedSnapshotOpsExt;

struct FirstByte<'a> {
    world: Option<&'a World>,
    byte: Option<u8>,
}

impl Write for FirstByte<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.byte.is_some() {
            if self.world.is_some() {
                return Err(io::Error::other("continued past expiry"));
            }
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.byte = bytes.first().copied();
        if let Some(w) = self.world {
            w.clock
                .advance(Duration::from_micros(500))
                .map_err(io::Error::other)?;
        }
        Ok(1)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn expiring() -> Test<World> {
    let w = open()?;
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"scope"),
                w.clerk,
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(MAIN_SCOPE),
            )
            .expiring_at(Timestamp::from_unix_micros(600)),
        )
    })?;
    Ok(w)
}

#[test]
fn a_grant_expiring_after_byte_one_fences_plaintext_and_ciphertext() -> Test {
    for tls in [false, true] {
        let w = expiring()?;
        let mut r = w.server.reactor()?;
        let id = if tls {
            super::transport::tls_subscriber(&mut r)?
        } else {
            ws(&mut r)?.0
        };
        w.balance(654)?;
        let mut writer = FirstByte {
            world: Some(&w),
            byte: None,
        };
        let p = r.step(id, &[], &mut writer)?;
        assert_eq!(writer.byte, Some(if tls { 0x17 } else { 0x82 }));
        assert!(p.closed);
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    }
    Ok(())
}

#[test]
fn a_started_frame_keeps_its_expiry_deadline_after_unsubscribe() -> Test {
    let w = expiring()?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    w.balance(654)?;
    let mut writer = FirstByte {
        world: None,
        byte: None,
    };
    assert!(r.step(id, &[], &mut writer)?.wants_write);
    assert!(
        r.step(id, &binary(&WorthFrame::Unsubscribe)?, &mut Stalled)?
            .wants_write
    );
    let until = Duration::from_micros(500);
    assert_eq!(r.next_timeout()?, Some(until));
    w.clock.advance(until)?;
    let mut out = Vec::new();
    assert!(r.step(id, &[], &mut out)?.closed);
    assert!(out.is_empty());
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

fn through_relation(hidden: bool) -> Test<Vec<u8>> {
    let w = open()?;
    let teller = w.home.session(w.teller)?;
    let a = create(&teller, HIDDEN, 20)?;
    let b = create(&teller, HIDDEN, 30)?;
    let viewer = w.home.session(w.clerk)?;
    let before = viewer.pin()?.disclosure_fingerprint()?;
    let mut r = w.server.reactor()?;
    let (id, _) = sse(&mut r)?;
    if hidden {
        teller
            .act(Run::fresh(RelateBackedBy {
                a,
                b,
                balance_a: None,
            }))?
            .executed()?;
        assert_ne!(before, viewer.pin()?.disclosure_fingerprint()?);
        assert!(step(&mut r, id, &[])?.is_empty());
    }
    w.balance(123)?;
    step(&mut r, id, &[])
}

#[test]
fn a_silently_adopted_hidden_relation_preserves_the_visible_delta() -> Test {
    let baseline = through_relation(false)?;
    assert!(baseline.starts_with(b"data: {\"Delta\":"));
    assert_eq!(
        String::from_utf8(through_relation(true)?)?,
        String::from_utf8(baseline)?
    );
    Ok(())
}

fn deposit(key: &str) -> Test<Vec<u8>> {
    binary(&WorthFrame::Action {
        path: "/deposit".into(),
        input: json!({"amount":1}),
        key: key.into(),
        expected: None,
    })
}

fn answer(balance: i64) -> Test<Vec<u8>> {
    let data = WorthBin::encode(&WorthFrame::Answer(
        json!({"outcome":"Executed","result":balance}),
    ))?;
    Ok([&[0x82, u8::try_from(data.len())?][..], &data].concat())
}

#[test]
fn unsubscribe_client_close_and_drain_preserve_admitted_answers() -> Test {
    for code in [None, Some(1000u16), Some(1001)] {
        let w = open()?;
        let mut r = w.server.reactor()?;
        let (id, _) = ws(&mut r)?;
        let mut input = deposit("admitted")?;
        let mut expected = answer(51)?;
        if let Some(code) = code {
            expected.extend([0x88, 2]);
            expected.extend(code.to_be_bytes());
        }
        match code {
            None => input.extend(binary(&WorthFrame::Unsubscribe)?),
            Some(1000) => input.extend(masked(0x88, &1000u16.to_be_bytes())?),
            Some(_) => {
                assert!(r.step(id, &input, &mut Stalled)?.wants_write);
                input.clear();
                w.server.begin_drain();
            }
        }
        let mut out = Vec::new();
        let p = r.step(id, &input, &mut out)?;
        assert_eq!(out, expected, "close {code:?}");
        assert_eq!(p.closed, code.is_some());
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    }
    Ok(())
}

#[test]
fn unsubscribe_completes_a_started_reset_and_preserves_the_socket() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    step(&mut r, id, &upgrade())?;
    let mut writer = FirstByte {
        world: None,
        byte: None,
    };
    assert!(r.step(id, &binary(&subscribe())?, &mut writer)?.wants_write);
    let mut out = vec![writer.byte.ok_or("no first byte")?];
    let p = r.step(id, &binary(&WorthFrame::Unsubscribe)?, &mut out)?;
    assert!(!p.closed);
    assert!(matches!(
        WorthBin::decode(payload(&out)?)?,
        WorthFrame::Reset { .. }
    ));
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    assert_eq!(step(&mut r, id, &masked(0x89, b"ok")?)?, b"\x8a\x02ok");
    Ok(())
}

#[test]
fn a_stalled_revocation_never_overfills_the_terminal_queue() -> Test {
    for (frames, bytes) in [(1, 4096), (2, 3)] {
        let w = world(
            HttpLimits {
                max_queued_frames: frames,
                max_queued_bytes: bytes,
                ..HttpLimits::default()
            },
            Pace::immediate(),
            || {},
        )?;
        let mut r = w.server.reactor()?;
        let id = r.connect(None)?;
        step(&mut r, id, &upgrade())?;
        if bytes < 8 {
            // Even the smallest protocol close must fit the byte budget.
            let mut out = Vec::new();
            let p = r.step(id, &[0x82, 0], &mut out)?;
            assert!(p.closed && out.len() <= bytes);
            continue;
        }
        step(&mut r, id, &binary(&subscribe())?)?;
        worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .deactivate_principal(w.clerk)?;
        let p = r.step(id, &[], &mut Stalled)?;
        assert!(p.closed);
        assert!(
            p.queued_frames <= frames && p.queued_bytes <= bytes,
            "{p:?}"
        );
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    }
    Ok(())
}

#[test]
fn a_commit_between_each_delivery_and_flush_cannot_starve_answers_or_pongs() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    for n in 1..=8 {
        let mut input = deposit(&format!("deposit-{n}"))?;
        input.extend(masked(0x89, b"ok")?);
        let bytes = step(&mut r, id, &input)?;
        let mut expected = answer(50 + n)?;
        expected.extend(b"\x8a\x02ok");
        assert!(bytes.ends_with(&expected), "missing reply at {n}");
        if n > 1 {
            assert!(bytes.len() > expected.len(), "live delta starved");
        }
    }
    assert!(r.step(id, &deposit("stalled")?, &mut Stalled)?.wants_write);
    w.clock.advance(HttpLimits::default().write_timeout)?;
    assert!(r.step(id, &[], &mut Stalled)?.closed);
    Ok(())
}

#[test]
fn revocation_before_or_during_drain_replaces_stalled_answers_with_only_a_4003_close() -> Test {
    for subscribed in [false, true] {
        for during in [false, true] {
            for suspend in [false, true] {
                if !subscribed && !suspend {
                    continue;
                }
                let w = open()?;
                let mut r = w.server.reactor()?;
                let id = r.connect(None)?;
                step(&mut r, id, &upgrade())?;
                if subscribed {
                    step(&mut r, id, &binary(&subscribe())?)?;
                }
                let p = r.step(id, &deposit("queued")?, &mut Stalled)?;
                assert_eq!(p.queued_bytes, answer(51)?.len());
                if during {
                    w.server.begin_drain();
                    let p = r.step(id, &[], &mut Stalled)?;
                    assert!(p.wants_write && !p.closed);
                }
                let g = worth_query_ops::OpsHome::new(&w.home).governance();
                if suspend {
                    g.deactivate_principal(w.clerk)?;
                } else {
                    w.home.govern(|tx| {
                        tx.revoke(
                            GrantTarget::Scope(MAIN_SCOPE),
                            worth_query_host::grant_named(b"scope"),
                        )
                    })?;
                }
                if !during {
                    w.server.begin_drain();
                }
                let mut out = Vec::new();
                let p = r.step(id, &[], &mut out)?;
                assert!(p.closed);
                assert_eq!(
                    out,
                    [0x88, 2, 0x0f, 0xa3],
                    "subscribed={subscribed} during={during} suspend={suspend}"
                );
                assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
            }
        }
    }
    Ok(())
}

#[test]
fn an_unsent_drain_close_yields_its_single_queue_slot_to_revocation() -> Test {
    let w = world(
        HttpLimits {
            max_queued_frames: 1,
            ..HttpLimits::default()
        },
        Pace::immediate(),
        || {},
    )?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    w.server.begin_drain();
    let pending = r.step(id, &[], &mut Stalled)?;
    assert_eq!((pending.queued_frames, pending.queued_bytes), (1, 4));
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.clerk)?;
    let replaced = r.step(id, &[], &mut Stalled)?;
    assert!(!replaced.closed && replaced.wants_write);
    assert_eq!((replaced.queued_frames, replaced.queued_bytes), (1, 4));
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    let mut out = Vec::new();
    assert!(r.step(id, &[], &mut out)?.closed);
    assert_eq!(out, [0x88, 2, 0x0f, 0xa3]);
    Ok(())
}

#[test]
fn a_started_drain_close_cannot_resume_or_be_spliced_after_revocation() -> Test {
    for (tls, written) in [(false, true), (true, true), (true, false)] {
        let w = open()?;
        let mut r = w.server.reactor()?;
        let id = if tls {
            super::transport::tls_subscriber(&mut r)?
        } else {
            ws(&mut r)?.0
        };
        w.server.begin_drain();
        if written {
            let mut first = FirstByte {
                world: None,
                byte: None,
            };
            assert!(r.step(id, &[], &mut first)?.wants_write);
            assert_eq!(first.byte, Some(if tls { 0x17 } else { 0x88 }));
        } else {
            // Encryption commits the record even when the first write blocks.
            assert!(r.step(id, &[], &mut Stalled)?.wants_write);
        }
        worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .deactivate_principal(w.clerk)?;
        let mut tail = Vec::new();
        assert!(r.step(id, &[], &mut tail)?.closed);
        assert!(tail.is_empty());
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    }
    Ok(())
}
