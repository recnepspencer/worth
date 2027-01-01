//! Immediate-watch slice of HostSessionLifecycle's checked Ops trace.
//! This replays its disclosed row counts and evaluation numbers while
//! other host operations (branch and schedule work) stay outside the slice.
use super::bank::*;
use worth_net::*;
use worth_query_host::{GrantTarget, MAIN};

const TRACE: &str = include_str!("../../../../proofs/quint/host/ops_session.itf.json");

fn observation(
    index: usize,
    op: &str,
    who: u8,
    a: i64,
    outcome: &str,
    result: (usize, u64),
) -> Test {
    let (v1, v2) = result;
    let actual = format!(
        r##"    {{ "#meta": {{ "index": {index} }}, "op": "{op}", "who": {{ "#bigint": "{who}" }}, "a": {{ "#bigint": "{a}" }}, "b": {{ "#bigint": "0" }}, "c": {{ "#bigint": "0" }}, "outcome": "{outcome}", "v1": {{ "#bigint": "{v1}" }}, "v2": {{ "#bigint": "{v2}" }} }},"##
    );
    assert_eq!(TRACE.lines().nth(index + 4).ok_or("missing state")?, actual);
    Ok(())
}

#[test]
fn host_session_lifecycle_immediate_watch_and_revocation() -> Test {
    let w = World::new()?;
    insert(&w.home, w.author, 1)?;
    insert(&w.home, w.author, 2)?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, reset) = open(&mut s, &server, &client, None)?;
    observation(56, "watch", 0, 0, "ok", (0, 0))?;
    let WorthFrame::Reset {
        page: ProjectionValue::Page(rows),
        ..
    } = reset
    else {
        return Err("expected initial page".into());
    };
    observation(
        57,
        "poll",
        0,
        0,
        "changed",
        (rows.len(), c.sequence().ok_or("no lease")?),
    )?;
    c.credit(LIVE, 2)?;
    send(&mut c, &mut s, id)?;
    w.balance(0)?;
    observation(58, "edit", 2, 0, "ok", (0, 0))?;
    let WorthFrame::Delta { changes, .. } = read(&mut c, &mut s, id)? else {
        return Err("missing delta".into());
    };
    assert!(
        matches!(changes.as_slice(),[ProjectionValue::Update(row)] if row.fields==[(2,Scalar::Int(0))] && rows.iter().any(|old|old.id==row.id))
    );
    observation(
        59,
        "poll",
        0,
        0,
        "changed",
        (rows.len(), c.sequence().ok_or("no lease")?),
    )?;
    let mut output = Vec::new();
    s.step(id, &[], Some(&mut output))?;
    assert!(output.is_empty());
    observation(
        60,
        "poll",
        0,
        0,
        "quiet",
        (0, c.sequence().ok_or("no lease")?),
    )?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Branch(MAIN),
            worth_query_host::Home::<bank_program::Bank>::role_grant::<bank_program::Clerk>(
                w.reader, "main",
            ),
        )
    })?;
    observation(72, "revoke", 0, 0, "ok", (0, 0))?;
    assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::Revoked);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}
