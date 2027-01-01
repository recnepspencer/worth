//! A stream's lease is bounded by the reader's grant window as it stood
//! when the stream joined. That bound never goes stale: any edit to the
//! window moves the reader's posture, which ends the stream on its next
//! step, and the stream that replaces it is bounded by the new window.
use super::bank::*;
use std::time::Duration;
use worth_net::*;
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget};

/// Reissues the reader's scope grant, lapsing `after` the opening clock.
fn view(w: &World, after: Duration) -> Test {
    let lapses = Timestamp::from_unix_micros(100 + i64::try_from(after.as_micros())?);
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::Home::<bank_program::Bank>::role_grant::<bank_program::Clerk>(
                    w.reader, "Account",
                ),
                w.reader,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(SCOPE),
            )
            .expiring_at(lapses),
        )
    })?;
    Ok(())
}

/// Edits the window under a joined stream: the stream is revoked at once,
/// and its replacement's lease ends at `lease` micros.
fn reissue(w: &World, edit: Duration, lease: i64) -> Test<(Server, ConnectionId, Client)> {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    view(w, edit)?;
    w.clock.advance(Duration::from_secs(1))?;
    assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::Revoked);
    let (id, c, _) = open(&mut s, &server, &client, None)?;
    assert_eq!(c.lease_deadline(), Some(Timestamp::from_unix_micros(lease)));
    Ok((s, id, c))
}

#[test]
fn a_shorter_window_installed_after_join_revokes_at_its_own_expiry() -> Test {
    let w = World::new()?;
    let (mut s, id, mut c) = reissue(&w, Duration::from_secs(10), 10_000_100)?;
    w.clock.advance(Duration::from_secs(9))?;
    assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::Revoked);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn an_extended_window_serves_past_the_old_expiry() -> Test {
    let w = World::new()?;
    view(&w, Duration::from_secs(5))?;
    let (mut s, id, mut c) = reissue(&w, Duration::from_secs(60), 31_000_100)?;
    c.credit(LIVE, 1)?;
    send(&mut c, &mut s, id)?;
    w.clock.advance(Duration::from_secs(10))?;
    w.balance(61)?;
    assert!(s.wait(Some(Duration::ZERO))?);
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Delta { .. }
    ));
    Ok(())
}
