//! Replaying terminal notification custody does not reopen external dispatch.
use std::net::SocketAddr;

use bank_http_adapter::{
    BankHttpCorrectionCommit, BankHttpEstateNotificationOutcome, BankHttpMutationOutcome,
    BankHttpRecoveryStatus,
};
use bank_user_node::{BankUserNodeEstateNotificationOutcome, BankUserNodeMutationOutcome};

pub async fn assert_original_notice_replays(
    client: &reqwest::Client,
    node: SocketAddr,
    original: &serde_json::Value,
    original_commit: &BankHttpCorrectionCommit,
) {
    let mut request = original.clone();
    request["request_id"] = serde_json::json!("callback-key-replay");
    let replay = super::super::post_node::<BankUserNodeEstateNotificationOutcome>(
        client,
        node,
        "/v1/estate/notify-death",
        &request,
    )
    .await;
    let BankUserNodeEstateNotificationOutcome::Forwarded {
        response:
            BankHttpEstateNotificationOutcome::Owning {
                outcome:
                    BankHttpMutationOutcome::Recorded {
                        custody_id,
                        sequence,
                        commit,
                        ..
                    },
            },
    } = replay
    else {
        panic!("terminal notification replay must return its original recorded commit: {replay:?}");
    };
    assert_eq!(&commit.native_commit, original_commit);
    assert_eq!(commit.emitted_effect_count, 1);

    let closed = super::super::node_mutation(
        client,
        node,
        &serde_json::json!({
            "request_id": "callback-key-replay-close",
            "command": "close",
            "custody_id": custody_id,
            "sequence": sequence + 1,
            "controls": { "deadline_milliseconds": 5_000 }
        }),
    )
    .await;
    let BankUserNodeMutationOutcome::Forwarded {
        response:
            BankHttpMutationOutcome::RecordedRailRecoveryReady {
                commit: closed_commit,
                recovery_status: BankHttpRecoveryStatus::Completed,
                ..
            },
    } = closed
    else {
        panic!("recorded notification replay must close as already completed: {closed:?}");
    };
    assert_eq!(closed_commit, commit);
}
