//! Every refusal the server writes to a principal, compared byte for byte
//! (status line, headers and body) between homes that differ only in rows
//! that principal may not read.

use std::collections::BTreeMap;

mod program;
mod requests;

use program::{world, Sealed, Test, SEALED_WORLDS};
use requests::{answer, bytes, server, Told, EDITS, EXECUTED, ROUTES};

/// What the server writes for `what`, asked of a fresh home of each kind.
fn answers(what: &str) -> Test<BTreeMap<Sealed, Vec<u8>>> {
    let mut answers = BTreeMap::new();
    let sent = bytes(what, world(Sealed::Plain)?.rows.hidden);
    for sealed in SEALED_WORLDS {
        let world = world(sealed)?;
        let asked = bytes(what, world.rows.hidden);
        assert_eq!(asked, sent, "every home is asked the same bytes");
        answers.insert(sealed, answer(&server(&world)?, &asked)?);
    }
    Ok(answers)
}

/// The problem code an answer carries, or [`EXECUTED`].
fn code(answer: &[u8]) -> Test<String> {
    let text = std::str::from_utf8(answer)?;
    let (head, body) = text.split_once("\r\n\r\n").ok_or("head")?;
    if head.starts_with("HTTP/1.1 2") {
        return Ok(EXECUTED.into());
    }
    let problem: serde_json::Value = serde_json::from_str(body)?;
    let code = problem.get("code").and_then(serde_json::Value::as_str);
    Ok(code.ok_or("code")?.into())
}

#[test]
fn every_answer_is_alike_whatever_stands_in_rows_the_caller_may_not_read() -> Test {
    for (what, told) in EDITS.iter().chain(ROUTES) {
        let answers = answers(what)?;
        let plain = answers.get(&Sealed::Plain).ok_or("plain")?;
        match told {
            Told::Alike(expected) => {
                assert_eq!(code(plain)?, *expected, "{what}");
                for (sealed, answer) in &answers {
                    let written = String::from_utf8_lossy(answer);
                    assert!(answer == plain, "{what} in {sealed:?}: {written}");
                }
            }
            Told::Withheld => {
                let (mut landed, mut refused) = (Vec::new(), Vec::new());
                for (sealed, answer) in &answers {
                    match code(answer)? == EXECUTED {
                        true => landed.push(answer),
                        false => refused.push((sealed, answer)),
                    }
                }
                // Both arms are reached, so the comparison is not vacuous.
                assert!(!landed.is_empty() && !refused.is_empty(), "{what}");
                let absent = answer_of_an_absent_route()?;
                for (sealed, answer) in refused {
                    let written = String::from_utf8_lossy(answer);
                    assert!(*answer == absent, "{what} in {sealed:?}: {written}");
                }
                assert!(
                    landed.iter().all(|answer| Some(answer) == landed.first()),
                    "{what}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn missing_withheld_and_hidden_rule_share_the_entire_response() -> Test {
    let absent = answer_of_an_absent_route()?;
    for what in [
        "read the hidden row",
        "read the withheld field",
        "contest the table",
    ] {
        let worlds = answers(what)?;
        assert_eq!(worlds.get(&Sealed::Alarmed), Some(&absent), "{what}");
    }
    Ok(())
}

/// Every owned code the server told a principal is one the refusal model
/// rules a principal may be told, not one only the operating process meets.
#[test]
fn a_code_told_over_http_is_ruled_a_principals() -> Test {
    let rulings = include_str!("../../../../proofs/lean/HostSoundness/RefusalNonInterference.lean");
    let mut owned = 0;
    for (what, told) in EDITS.iter().chain(ROUTES) {
        let Told::Alike(code) = told else { continue };
        if !code.starts_with("REL_") && !code.starts_with("HOST_") {
            continue;
        }
        let ruled = rulings.split_once(&format!("(\"{code}\", ."));
        let (_, ruling) = ruled.ok_or(*what)?;
        assert!(!ruling.starts_with("operator"), "{what}: {code}");
        owned += 1;
    }
    assert!(owned > 0);
    Ok(())
}

/// The refusal that says only that something was not found.
fn answer_of_an_absent_route() -> Test<Vec<u8>> {
    let world = world(Sealed::Plain)?;
    let asked = bytes("no such route", world.rows.hidden);
    answer(&server(&world)?, &asked)
}

/// A rule and a gate over the same unread row refuse the same write: which
/// of the two holds is a fact about that row.
#[test]
fn a_write_is_refused_alike_by_a_rule_and_by_a_gate_over_unread_rows() -> Test {
    let answers = answers("contest the table")?;
    let answer = |sealed| answers.get(&sealed).ok_or("a sealed world");
    assert_eq!(code(answer(Sealed::Alarmed)?)?, "NOT_AVAILABLE");
    assert_eq!(answer(Sealed::Alarmed)?, answer(Sealed::Frozen)?);
    assert_eq!(code(answer(Sealed::Plain)?)?, EXECUTED);
    Ok(())
}

#[test]
fn error_display_is_human_readable_and_exposes_host_source() {
    use std::error::Error as StdError;
    let host = worth_http::Error::Host(worth_query_host::Error::foreign_view());
    assert!(host.source().is_some(), "Host error must expose .source()");
    assert!(
        !host.to_string().contains("Host("),
        "Display must not emit Debug format: {host}"
    );
    let busy = worth_http::Error::Busy;
    assert!(busy.source().is_none());
    assert_eq!(busy.to_string(), "server is busy; retry later");
}
