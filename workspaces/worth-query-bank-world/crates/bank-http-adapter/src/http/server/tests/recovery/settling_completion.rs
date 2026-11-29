//! Safe retry of an effect whose completion is settling, then settled.
//!
//! A rail completion that is still publishing asks the caller to try again
//! later. Once the completion holds, retry answers already-completed with the
//! original commit and no refresh.
//! Protocol v2 introduced that outcome; a v1 decoder cannot read it, so a v1
//! request is refused before any answer.

use super::super::super::super::protocol::{
    BankHttpCommitDescription, BankHttpDenial, BankHttpNextAction,
    BankHttpRecoverySafeRetryOutcome, BankHttpRecoveryStatus,
};
use super::*;
use std::net::SocketAddr;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};
use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
use worth_query_host::facade::primary_graph::{
    WorthQueryExternalDispatchRequest, WorthQueryExternalEffectTransport,
    WorthQueryExternalTransportOutcome, WorthQueryInboundOccurrenceClaims,
    WorthQueryInboundOccurrenceVerifier, WorthQueryInboundVerificationDenial,
};

struct CompletingTransport {
    contacts: AtomicUsize,
    observed: Mutex<Option<EstateRailSource>>,
}

impl WorthQueryExternalEffectTransport for CompletingTransport {
    fn dispatch(
        &self,
        request: WorthQueryExternalDispatchRequest<'_>,
    ) -> WorthQueryExternalTransportOutcome {
        self.contacts.fetch_add(1, Ordering::SeqCst);
        *self.observed.lock().unwrap() = Some(EstateRailSource {
            family: request.correlation_family().as_str().into(),
            token: *request.correlation_token(),
            payload: request.payload().to_vec(),
        });
        WorthQueryExternalTransportOutcome::Completed
    }
}

struct EstateRailSource {
    family: String,
    token: [u8; 32],
    payload: Vec<u8>,
}

impl WorthQueryInboundOccurrenceVerifier for EstateRailSource {
    fn audience(&self) -> &str {
        "bank-http-settling-completion"
    }

    fn source_identity(&self) -> &str {
        "rail-primary"
    }

    fn protocol_identity(&self) -> &BoundaryProtocolIdentity {
        static IDENTITY: BoundaryProtocolIdentity =
            BoundaryProtocolIdentity::new("bank.estate.death-notification");
        &IDENTITY
    }

    fn protocol_version(&self) -> BoundaryProtocolVersion {
        BoundaryProtocolVersion::new(1)
    }

    fn verify(
        &self,
        envelope: &[u8],
        now: u64,
        _maximum_work: std::num::NonZeroU64,
    ) -> Result<WorthQueryInboundOccurrenceClaims, WorthQueryInboundVerificationDenial> {
        assert_eq!(envelope, b"estate-completion");
        Ok(WorthQueryInboundOccurrenceClaims {
            audience: self.audience().into(),
            source_identity: self.source_identity().into(),
            key_epoch: 1,
            message_identity: [3; 32],
            signed_meaning_digest: [4; 32],
            issued_at_unix_seconds: now,
            expires_at_unix_seconds: now + 60,
            protocol_identity: self.protocol_identity().clone(),
            protocol_version: self.protocol_version(),
            correlation_family: self.family.clone(),
            correlation_token: self.token,
            payload: self.payload.clone(),
        })
    }
}

async fn safe_retry(
    client: &reqwest::Client,
    address: SocketAddr,
    action: &RecoveryAction,
    request_id: &str,
    token: &str,
) -> BankHttpRecoverySafeRetryOutcome {
    post_typed::<BankHttpRecoverySafeRetryOutcome>(
        client,
        address,
        "/v1/recovery/safe-retry",
        &recovery_request(action, request_id, token),
    )
    .await
}

fn assert_try_again_later(outcome: &BankHttpRecoverySafeRetryOutcome, state: &str) {
    assert!(
        matches!(
            outcome,
            BankHttpRecoverySafeRetryOutcome::Denied {
                denial: BankHttpDenial {
                    kind: BankHttpDenialKind::Unavailable,
                    next_action: BankHttpNextAction::Retry,
                },
                ..
            }
        ),
        "{state} must ask the caller to try again later: {outcome:?}"
    );
}

/// The safe-retry outcomes protocol v1 declared, keyed by the same tag.
#[derive(serde::Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum ProtocolV1SafeRetryOutcome {
    Applied {},
    Denied {},
}

fn decodes_as_protocol_v1(outcome: &BankHttpRecoverySafeRetryOutcome) -> bool {
    let body = serde_json::to_value(outcome).expect("the outcome encodes");
    serde_json::from_value::<ProtocolV1SafeRetryOutcome>(body).is_ok()
}

fn assert_already_completed(
    outcome: BankHttpRecoverySafeRetryOutcome,
    original: BankHttpCommitDescription,
) {
    match outcome {
        BankHttpRecoverySafeRetryOutcome::AlreadyCompleted { commit, .. } => {
            assert_eq!(
                commit, original,
                "already-completed names the original commit"
            );
        }
        other => panic!("a settled completion must answer already-completed: {other:?}"),
    }
}

#[tokio::test]
async fn settling_completion_asks_to_retry_later_then_answers_already_completed() {
    let application = Arc::new(application(AccountId::new(100).unwrap()));
    let transport = Arc::new(CompletingTransport {
        contacts: AtomicUsize::new(0),
        observed: Mutex::new(None),
    });
    application
        .runtime
        .install_external_effect_transport(transport.clone())
        .expect("rail port should install once");
    let (server, _mutation_continuation) = bind_application(
        Arc::clone(&application),
        BankHttpServerConfiguration::local_ephemeral(),
    )
    .await
    .expect("HTTP server should bind")
    .into_parts();
    let server = server.activate();
    let client = reqwest::Client::new();
    let address = server.local_address();
    let action = recovery_action();
    let (original, token) = rail_notification_parts(
        close_notification(
            &client,
            address,
            notify(&client, address, &action, "settling-commit").await,
        )
        .await,
    );
    assert_eq!(transport.contacts.load(Ordering::SeqCst), 1);

    let pending = safe_retry(&client, address, &action, "publication-pending", &token).await;
    assert_try_again_later(&pending, "a pending completion publication");

    let source = transport.observed.lock().unwrap().take().unwrap();
    let route = application
        .runtime
        .install_estate_rail_completion_verifier(Arc::new(source))
        .expect("the estate rail source installs once");
    let scope = worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope::new(
        None,
        worth_query_host::facade::admission::authenticated_principal::WorthQueryCancellationSource::new().token(),
        application.runtime.request_clock().clone(),
    );
    let receipt = application
        .runtime
        .receive_estate_rail_completion(&route, b"estate-completion", &scope)
        .unwrap();
    assert_eq!(
        receipt.posture(),
        worth_query_host::facade::primary_graph::WorthQueryInboundReceiptPosture::Performed
    );
    let completed = safe_retry(&client, address, &action, "completed", &token).await;
    assert!(
        decodes_as_protocol_v1(&pending),
        "the v1 decoder reads the outcomes v1 declared"
    );
    assert!(
        !decodes_as_protocol_v1(&completed),
        "a v1 decoder rejects already-completed, so the shape needs a fresh version"
    );
    assert_already_completed(completed, original);
    let mut protocol_v1 = recovery_request(&action, "completed-v1", &token);
    protocol_v1["protocol"] = "v1".into();
    let refused = post_typed::<BankHttpRecoverySafeRetryOutcome>(
        &client,
        address,
        "/v1/recovery/safe-retry",
        &protocol_v1,
    )
    .await;
    assert!(
        matches!(
            refused,
            BankHttpRecoverySafeRetryOutcome::Denied {
                denial: BankHttpDenial {
                    kind: BankHttpDenialKind::UnsupportedProtocol,
                    next_action: BankHttpNextAction::CorrectRequest,
                },
                ..
            }
        ),
        "a v1 client is refused rather than sent a shape it cannot decode: {refused:?}"
    );
    let replay = safe_retry(&client, address, &action, "completed-replay", &token).await;
    assert_already_completed(replay, original);
    assert_eq!(
        transport.contacts.load(Ordering::SeqCst),
        1,
        "no refused or settled retry contacted the rail"
    );

    let commit_replay = notify(&client, address, &action, "settled-commit-replay").await;
    let commit_replay = close_notification(&client, address, commit_replay).await;
    assert!(
        matches!(
            commit_replay,
            crate::http::protocol::BankHttpMutationOutcome::RecordedRailRecoveryReady {
                recovery_status: BankHttpRecoveryStatus::Completed,
                ..
            }
        ),
        "the commit replay reports the completed recovery: {commit_replay:?}"
    );
    server.shutdown().await.expect("server should shut down");
    assert!(_mutation_continuation.finish().await.is_ok());
}
