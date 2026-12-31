//! The caller a certificate maps to is admitted as HTTP admits the same
//! caller: its purpose decides what its stream discloses and which watch it
//! shares, its expiry bounds its lease, and its connection is revoked once
//! its login ends.
use super::bank::*;
use bank_program::Board;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use worth_http::AuthenticatedCaller;
use worth_net::*;
use worth_query_decl::{Ability, PurposeId, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget};

const AUDIT: PurposeId = PurposeId::new(3);

/// A server naming the reader, as `callers` describes it for each client.
fn serve(w: &World, server: &Keys, callers: Vec<(Keys, AuthenticatedCaller)>) -> Test<Server> {
    let (keys, callers): (Vec<_>, Vec<_>) = callers.into_iter().unzip();
    let identity = server.trust(&keys)?;
    let certs: Vec<_> = keys.into_iter().map(|k| k.cert).zip(callers).collect();
    let mut s = Server::new(
        w.home.clone(),
        identity,
        move |der| {
            let held = certs.iter().find(|(cert, _)| cert.as_ref() == der);
            held.map(|(_, caller)| caller.clone())
        },
        [11; 32],
        16,
    )?;
    s.register::<Board>(|params| params.is_empty().then_some(Board))?;
    Ok(s)
}

fn copy(keys: &Keys) -> Keys {
    Keys {
        cert: keys.cert.clone(),
        key: keys.key.clone(),
    }
}

/// Whether any row of `frame` shows the tax, 42.
fn shows_tax(frame: &WorthFrame) -> Test<bool> {
    let WorthFrame::Reset {
        page: ProjectionValue::Page(rows),
        ..
    } = frame
    else {
        return Err(format!("expected a page: {frame:?}").into());
    };
    assert_eq!(rows.len(), 1);
    let shows =
        |row: &worth_http::ProjectedRow| row.fields.iter().any(|(_, v)| *v == Scalar::Int(42));
    Ok(rows.iter().any(shows))
}

#[test]
fn one_principals_two_purposes_never_share_a_stream() -> Test {
    for audit_first in [true, false] {
        let w = World::new()?;
        let sensitive = Rights::of(&[Ability::ReadSensitive]);
        let scope = GrantTarget::Scope(SCOPE);
        w.home.govern(|tx| {
            tx.grant(
                &Grant::allow(
                    worth_query_host::grant_named(b"audit"),
                    w.reader,
                    sensitive,
                    scope,
                )
                .for_purpose(AUDIT),
            )
        })?;
        let (server, plain, audit) = (Keys::new()?, Keys::new()?, Keys::new()?);
        let auditing = AuthenticatedCaller {
            purpose: Some(AUDIT),
            ..caller(b"reader")
        };
        let callers = vec![(copy(&plain), caller(b"reader")), (copy(&audit), auditing)];
        let mut s = serve(&w, &server, callers)?;
        let mut order = [(&plain, false), (&audit, true)];
        if audit_first {
            order.reverse();
        }
        // Both streams stay open, so the second would join a shared watch.
        let mut open_streams = Vec::new();
        for (client, audits) in order {
            let (id, c, first) = open(&mut s, &server, client, None)?;
            assert_eq!(shows_tax(&first)?, audits, "audit first: {audit_first}");
            open_streams.push((id, c));
        }
    }
    Ok(())
}

#[test]
fn a_streams_lease_ends_with_its_credential() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let expires_at = Timestamp::from_unix_micros(5_000_100);
    let expiring = AuthenticatedCaller {
        expires_at: Some(expires_at),
        ..caller(b"reader")
    };
    let mut s = serve(&w, &server, vec![(copy(&client), expiring)])?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    assert_eq!(c.lease_deadline(), Some(expires_at));
    // A renewal cannot carry the lease past it.
    w.clock.advance(Duration::from_secs(4))?;
    w.balance(61)?;
    c.credit(LIVE, 2)?;
    send(&mut c, &mut s, id)?;
    read(&mut c, &mut s, id)?;
    assert_eq!(c.lease_deadline(), Some(expires_at));
    w.clock.advance(Duration::from_secs(1))?;
    assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::Revoked);
    assert!(open(&mut s, &server, &client, None).is_err());
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn ending_a_login_revokes_its_stream_and_admits_it_no_more() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let session = Some([5; 16]);
    let login = AuthenticatedCaller {
        session_id: session,
        ..caller(b"reader")
    };
    let mut s = serve(&w, &server, vec![(copy(&client), login)])?;
    let stands = Arc::new(AtomicBool::new(true));
    let judged = stands.clone();
    s.judge_logins(move |caller, _| caller.session_id == session && judged.load(Ordering::SeqCst));
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    stands.store(false, Ordering::SeqCst);
    assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::Revoked);
    assert!(open(&mut s, &server, &client, None).is_err());
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}
