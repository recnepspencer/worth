//! `POST /v1/branches/merge`: a merge that cannot be decided answers `409` with
//! its conflicts, an unauthorized principal `403` with the platform's summary,
//! alike whatever the ledger holds, and a clean merge `200`.
use std::sync::Arc;

use super::super::super::protocol::{
    BankHttpBranchMergeOutcome as Outcome, BankHttpRefusalCategory,
};
use super::fixture::branch_ledger::{branch_ledger, OPENING};
use super::{bind_application, BankHttpServerConfiguration};

fn merge(subject: &str, source: &str) -> serde_json::Value {
    serde_json::json!({
        "protocol": "v4",
        "request_id": "merge",
        "credential": { "id_token": subject, "access_token": subject, "nonce": "n" },
        "controls": { "deadline_milliseconds": 5_000 },
        "source": source,
    })
}

async fn post(endpoint: &str, body: serde_json::Value) -> (u16, String) {
    let response = reqwest::Client::new()
        .post(endpoint)
        .json(&body)
        .send()
        .await
        .expect("the merge request completes");
    let status = response.status().as_u16();
    (
        status,
        response.text().await.expect("the merge answer reads"),
    )
}

fn decoded(body: &str) -> Outcome {
    serde_json::from_str(body).expect("the merge answer is typed")
}

#[tokio::test]
async fn ledger_branch_merges_answer_409_for_conflicts_403_for_strangers_and_200_when_clean() {
    let ledger = Arc::new(branch_ledger());
    // One withdrawal, reversed on the serving ledger and again on a branch:
    // merged, it would refund the customer twice.
    let journal = ledger.withdraw("slip-7", 2_000, None).await;
    let disputed = ledger.cut("disputed").await;
    ledger.reverse(journal, "reversal-main", None).await;
    ledger
        .reverse(journal, "reversal-branch", Some(disputed))
        .await;
    let clean = ledger.cut("clean").await;
    ledger.withdraw("slip-8", 500, Some(clean)).await;
    let (server, _continuation) = bind_application(
        Arc::clone(&ledger),
        BankHttpServerConfiguration::local_ephemeral(),
    )
    .await
    .unwrap()
    .into_parts();
    let server = server.activate();
    let endpoint = format!("http://{}/v1/branches/merge", server.local_address());

    let (status, body) = post(&endpoint, merge("supervisor", "disputed")).await;
    assert_eq!(status, 409, "{body}");
    let Outcome::Conflicted {
        conflicts,
        review_packet,
        ..
    } = decoded(&body)
    else {
        panic!("a conflicted merge lists its conflicts: {body}");
    };
    let [conflict] = conflicts.as_slice() else {
        panic!("one rule is broken: {body}");
    };
    assert_eq!(conflict.kind, "post_merge_invariant");
    assert_eq!(conflict.subject, "invariant");
    assert_eq!(
        conflict.subject_detail["Invariant"]["rule"]["Declared"]["rule_id"],
        serde_json::json!("BankSingleReversal"),
        "double-reversal 409 carries its structured invariant rule: {body}"
    );
    assert!(
        review_packet
            .version
            .as_deref()
            .is_some_and(|version| !version.is_empty()),
        "409 carries canonical conflict review packet version: {body}"
    );
    let reversal_digest = review_packet
        .digest
        .as_deref()
        .expect("409 carries canonical SHA-256 conflict packet digest");
    assert!(
        reversal_digest.len() == 64 && reversal_digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "409 digest is a 64-hex SHA-256 digest: {reversal_digest}"
    );
    // Re-posting the same conflicted merge produces the exact same canonical digest.
    let (repeat_status, repeat_body) = post(&endpoint, merge("supervisor", "disputed")).await;
    assert_eq!(repeat_status, 409, "{repeat_body}");
    let Outcome::Conflicted {
        review_packet: repeat_packet,
        ..
    } = decoded(&repeat_body)
    else {
        panic!("repeated conflicted merge still answers 409: {repeat_body}");
    };
    assert_eq!(
        repeat_packet.version, review_packet.version,
        "409 conflict packet version is deterministic"
    );
    assert_eq!(
        repeat_packet.digest, review_packet.digest,
        "409 conflict packet SHA-256 digest is deterministic across repeated previews"
    );
    assert!(
        review_packet
            .review
            .as_deref()
            .is_some_and(|handle| handle.starts_with("wm1.")),
        "409 carries a bound review handle: {body}"
    );
    assert!(
        !review_packet.merge_bases.is_empty(),
        "409 review packet names its merge bases: {body}"
    );
    assert!(
        review_packet.preview["conflicts"]
            .as_array()
            .is_some_and(|items| items.len() == 1),
        "409 review packet embeds the platform preview: {body}"
    );

    // Two debits whose sum exceeds the account's balance also answer 409 with
    // a distinct structured invariant subject and bound ReviewPacket, and move nothing.
    let overdraw = ledger.cut("overdraw").await;
    ledger
        .withdraw("slip-over-draft", 6_000, Some(overdraw))
        .await;
    ledger.withdraw("slip-over-main", 6_000, None).await;
    let (status, over_body) = post(&endpoint, merge("supervisor", "overdraw")).await;
    assert_eq!(status, 409, "{over_body}");
    let Outcome::Conflicted {
        conflicts: over_conflicts,
        review_packet: over_packet,
        ..
    } = decoded(&over_body)
    else {
        panic!("an overdrawn merge lists its conflicts: {over_body}");
    };
    let [over_conflict] = over_conflicts.as_slice() else {
        panic!("one overdraft rule is broken: {over_body}");
    };
    assert_eq!(over_conflict.kind, "post_merge_invariant");
    assert_eq!(over_conflict.subject, "invariant");
    assert_eq!(
        over_conflict.subject_detail["Invariant"]["rule"]["Declared"]["rule_id"],
        serde_json::json!("BankNonNegativeBalance"),
        "overdraft 409 carries its structured invariant rule: {over_body}"
    );
    assert_ne!(
        over_conflict.subject_detail, conflict.subject_detail,
        "overdraft and double-reversal 409 payloads are structurally distinguishable"
    );
    assert_eq!(
        over_packet.version, review_packet.version,
        "overdraft 409 carries the same canonical conflict review packet version: {over_body}"
    );
    let over_digest = over_packet
        .digest
        .as_deref()
        .expect("overdraft 409 carries canonical SHA-256 conflict packet digest");
    assert!(
        over_digest.len() == 64 && over_digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "overdraft 409 digest is a 64-hex SHA-256 digest: {over_digest}"
    );
    assert_ne!(
        over_digest, reversal_digest,
        "overdraft and double-reversal conflict review packets carry distinct SHA-256 digests"
    );
    assert!(
        over_packet
            .review
            .as_deref()
            .is_some_and(|handle| handle.starts_with("wm1.")),
        "overdraft 409 carries a bound review handle: {over_body}"
    );
    assert!(!over_packet.merge_bases.is_empty());
    assert!(over_packet.preview["conflicts"]
        .as_array()
        .is_some_and(|items| items.len() == 1));

    // A stranger is refused before either branch is read: the answer for a
    // branch that holds a dispute is the answer for one that does not exist.
    let (status, refused) = post(&endpoint, merge("stranger", "disputed")).await;
    assert_eq!(status, 403, "{refused}");
    assert_eq!(
        post(&endpoint, merge("stranger", "nowhere")).await,
        (403, refused.clone())
    );
    let Outcome::Refused { refusal, .. } = decoded(&refused) else {
        panic!("a stranger's merge is refused: {refused}");
    };
    assert_eq!(refusal.category, BankHttpRefusalCategory::PermissionDenied);
    assert!(
        refusal.code.is_some(),
        "the owner's code is carried: {refused}"
    );
    assert!(
        !refused.contains("disputed") && !refused.contains("slip"),
        "{refused}"
    );

    let (status, body) = post(&endpoint, merge("supervisor", "clean")).await;
    assert_eq!(status, 200, "{body}");
    assert!(matches!(decoded(&body), Outcome::Merged { .. }), "{body}");
    let (status, body) = post(&endpoint, merge("supervisor", "clean")).await;
    assert_eq!(
        (status, decoded(&body)),
        (
            200,
            Outcome::AlreadyCurrent {
                request_id: "merge".into()
            }
        )
    );
    assert_eq!(
        ledger.balance("owner").await,
        OPENING - 6_000 - 500,
        "refunded once, overdrawn merge refused, clean debit merged"
    );
}
