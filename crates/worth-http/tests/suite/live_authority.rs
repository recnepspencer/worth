//! A live stream's grant window: any edit to it ends the stream at once,
//! and an untouched window ends it exactly at its expiry.
use super::bank::*;
use std::time::Duration;
use worth_http::Reactor;
use worth_query_decl::{Ability, EntityId, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget};

const SCOPE: GrantTarget = GrantTarget::Scope(MAIN_SCOPE);
const REVOKED: [u8; 8] = [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3];

/// Microseconds after the 100 at which `open` starts its clock.
fn until(w: &World, name: &[u8], who: EntityId, after: i64) -> Test {
    let expiry = Timestamp::from_unix_micros(100 + after);
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(name),
                who,
                Rights::of(&[Ability::Read]),
                SCOPE,
            )
            .expiring_at(expiry),
        )
    })?;
    Ok(())
}

fn ended(r: &mut Reactor<'_, Bank>, id: worth_http::ConnectionId) -> Test<(bool, Vec<u8>)> {
    let mut out = Vec::new();
    let closed = r.step(id, &[], &mut out)?.closed;
    Ok((closed, out))
}

#[test]
fn any_grant_edit_ends_a_live_stream_on_its_next_step() -> Test {
    type Edit = fn(&World) -> Test;
    let edits: [(&str, Edit); 5] = [
        ("shorten", |w| until(w, b"scope", w.clerk, 1_000)),
        ("renew", |w| until(w, b"scope", w.clerk, 90_000)),
        ("add", |w| until(w, b"extra", w.clerk, 1_000)),
        ("withdraw", |w| {
            Ok(w.home
                .govern(|tx| tx.revoke(SCOPE, worth_query_host::grant_named(b"scope")))
                .map(|_| ())?)
        }),
        ("replace", |w| {
            w.home
                .govern(|tx| tx.revoke(SCOPE, worth_query_host::grant_named(b"scope")))?;
            until(w, b"scope", w.clerk, 10_000)
        }),
    ];
    for (name, edit) in edits {
        let w = open()?;
        until(&w, b"scope", w.clerk, 10_000)?;
        let mut r = w.server.reactor()?;
        let (id, _) = ws(&mut r)?;
        w.clock.advance(Duration::from_micros(500))?;
        w.balance(61)?;
        assert!(step(&mut r, id, &[])?.len() > 2, "{name}: stream was idle");
        // A grant to somebody else leaves the stream alone.
        until(&w, b"other", w.teller, 1_000)?;
        assert_eq!(ended(&mut r, id)?, (false, Vec::new()), "{name}");
        edit(&w)?;
        assert_eq!(ended(&mut r, id)?, (true, REVOKED.to_vec()), "{name}");
        assert_eq!(
            worth_query_ops::OpsHome::new(&w.home).census()?.total(),
            0,
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn an_untouched_grant_window_ends_the_stream_exactly_at_its_expiry() -> Test {
    let w = open()?;
    until(&w, b"scope", w.clerk, 1_000)?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    // The window must survive a delivery that reevaluates the source.
    w.balance(61)?;
    assert!(!step(&mut r, id, &[])?.is_empty());
    assert_eq!(r.next_timeout()?, Some(Duration::from_micros(1_000)));
    w.clock.advance(Duration::from_micros(999))?;
    w.balance(62)?;
    let (closed, delta) = ended(&mut r, id)?;
    assert!(!closed && !delta.is_empty() && delta != REVOKED);
    assert_eq!(r.next_timeout()?, Some(Duration::from_micros(1)));
    w.clock.advance(Duration::from_micros(1))?;
    assert_eq!(r.next_timeout()?, Some(Duration::ZERO));
    assert_eq!(ended(&mut r, id)?, (true, REVOKED.to_vec()));
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}
