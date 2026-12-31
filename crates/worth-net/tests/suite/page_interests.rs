//! A commit wakes the reactor for a stream only when it changes what the
//! stream's own query reads, whatever else its reader may see.
use super::bank::*;
use bank_program::{BankOp, Minimum, Update};
use std::time::Duration;
use worth_net::*;
use worth_query_decl::BoundedVec;
use worth_query_host::Run;

fn commit(w: &World, op: BankOp) -> Test {
    w.home
        .session(w.author)?
        .act(Run::fresh(Update {
            scope: None,
            ops: BoundedVec::new(vec![op])?,
        }))?
        .executed()?;
    Ok(())
}

/// Whether anything has woken the reactor, without waiting.
fn woken(s: &mut Server) -> Test<bool> {
    Ok(s.wait(Some(Duration::ZERO))?)
}

#[test]
fn a_commit_to_a_table_or_field_the_stream_does_not_read_never_wakes_it() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    c.credit(LIVE, 2)?;
    send(&mut c, &mut s, id)?;
    while woken(&mut s)? {
        s.step(id, &[], None)?;
    }
    for number in 2..10 {
        commit(&w, BankOp::InsertCustomer { number })?;
        commit(
            &w,
            BankOp::SetNote {
                account: w.row,
                note: number,
            },
        )?;
        assert!(!woken(&mut s)?, "an unread table or field woke the stream");
    }
    w.balance(61)?;
    assert!(woken(&mut s)?);
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Delta { .. }
    ));
    Ok(())
}

#[test]
fn streams_of_one_reader_wake_apart_yet_all_end_with_its_authority() -> Test {
    let w = World::new()?;
    let keys = [Keys::new()?, Keys::new()?];
    let server = Keys::new()?;
    let mut s = Server::new(
        w.home.clone(),
        server.trust(&keys)?,
        |_| Some(super::keys::caller(b"reader")),
        [11; 32],
        8,
    )?;
    s.register::<Minimum>(|p| {
        Some(Minimum {
            amount: i64::from(*p.first()?),
        })
    })?;
    let mut streams = Vec::new();
    for (key, amount) in keys.iter().zip([10, 90]) {
        let mut c = Client::new(
            key.identity(&server)?,
            "localhost".try_into()?,
            s.verifying_key(),
        )?;
        c.subscribe(ProjectionStream::<Minimum>::new(vec![amount]), None)?;
        c.credit(LIVE, 4)?;
        let (id, c, _) = handshake(&mut s, c)?;
        streams.push((id, c));
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1,
        "one shared watch"
    );
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.reader)?;
    assert!(woken(&mut s)?);
    for (id, mut c) in streams {
        assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::Revoked);
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        0
    );
    Ok(())
}
