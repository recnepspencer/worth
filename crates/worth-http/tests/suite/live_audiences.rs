//! One principal acting for two purposes is two audiences of a live route:
//! neither stream is ever told what only the other's purpose discloses.

use super::bank::*;
use serde_json::{json, Value};
use worth_http::{ConnectionId, Reactor, WorthFrame};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, Run};

/// What an event stream was told by `bytes`.
fn event(bytes: &[u8]) -> Test<WorthFrame> {
    let text = std::str::from_utf8(bytes)?;
    let (_, data) = text.split_once("data: ").ok_or("missing event data")?;
    Ok(serde_json::from_str(data.trim())?)
}

/// The clerk's event stream over the board, under either credential, and
/// the balances on its first page.
fn stream(r: &mut Reactor<'_, Bank>, auditing: bool) -> Test<(ConnectionId, Vec<Value>)> {
    let id = r.connect(None)?;
    let asked = request("GET", "/board", "Accept: text/event-stream\r\n", "");
    let asked = match auditing {
        true => String::from_utf8(asked)?.replace("Bearer verified", "Bearer auditing"),
        false => String::from_utf8(asked)?,
    };
    let WorthFrame::Reset { page, .. } = event(&step(r, id, asked.as_bytes())?)? else {
        return Err("a stream opens with its page".into());
    };
    let rows = page.as_array().ok_or("missing page")?;
    let balances = (rows.iter()).map(|row| row.pointer("/fields/balance").cloned());
    let mut held: Vec<_> = (balances.collect::<Option<_>>()).ok_or("missing balance")?;
    held.sort_by_key(Value::as_i64);
    Ok((id, held))
}

#[test]
fn a_stream_is_never_shared_with_the_same_principals_other_purpose() -> Test {
    for auditing_first in [true, false] {
        let w = open()?;
        let read = Rights::of(&[Ability::Read]);
        let hidden = GrantTarget::Scope(HIDDEN);
        w.home.govern(|tx| {
            tx.grant(
                &Grant::allow(
                    worth_query_host::grant_named(b"audit"),
                    w.clerk,
                    read,
                    hidden,
                )
                .for_purpose(AUDIT),
            )
        })?;
        let teller = w.home.session(w.teller)?;
        let concealed = create(&teller, HIDDEN, 99)?;
        let mut r = w.server.reactor()?;
        // The same branch, principal, route and parameters, at once.
        let (first, shown) = stream(&mut r, auditing_first)?;
        let (second, also) = stream(&mut r, !auditing_first)?;
        let (auditor, clerk) = match auditing_first {
            true => ((first, shown), (second, also)),
            false => ((second, also), (first, shown)),
        };
        assert_eq!(auditor.1, [json!(50), json!(99)]);
        assert_eq!(
            clerk.1,
            [json!(50)],
            "the plain stream shows an audited row"
        );
        // Nor does either ride the other's later frames.
        teller
            .act::<Update, _>(Run::Fresh, w.teller, None, |d| {
                d.set(concealed, Account::BALANCE, 98)
            })?
            .executed()?;
        assert!(step(&mut r, clerk.0, &[])?.is_empty());
        let told = event(&step(&mut r, auditor.0, &[])?)?;
        let WorthFrame::Delta { changes, .. } = told else {
            return Err(format!("expected the audited change, not {told:?}").into());
        };
        let patch = changes.first().and_then(|c| c.pointer("/Update/patch"));
        assert_eq!(patch, Some(&json!({ "balance": 98 })));
    }
    Ok(())
}
