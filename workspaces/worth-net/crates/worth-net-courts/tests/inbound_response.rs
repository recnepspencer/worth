//! The HTTP responder receives Query's original custody result over a real wire.

use std::{
    num::NonZeroU64,
    sync::Arc,
    time::{Duration, SystemTime},
};

use bytes::Bytes;
use http::{header, Method, Response, StatusCode};
use http_body_util::Full;
use ring::digest::{digest, SHA256};
use worth_http::facade::{
    HttpInboundOutcome, HttpResponse, HttpRouteBuildError, ProblemDetails, WorthHttpRouter,
};
use worth_query_host::facade::{
    checkpoint_recovery::{BoundaryProtocolIdentity, BoundaryProtocolVersion},
    primary_graph::{
        WorthQueryExternalDispatchRequest, WorthQueryExternalEffectTransport,
        WorthQueryExternalTransportOutcome, WorthQueryInboundOccurrenceClaims,
        WorthQueryInboundOccurrenceVerifier, WorthQueryInboundReceiptPosture,
        WorthQueryInboundVerificationDenial,
    },
};

use crate::{
    wire::{request, Client, Protocol},
    world::{
        self,
        inbound_notice::{SendNotice, SendNoticeOperation, FAMILY, PROTOCOL, SOURCE},
        DocumentSchema, Documents, ReadDocument,
    },
};

const MESSAGE: [u8; 32] = [19; 32];

#[tokio::test]
async fn the_custom_response_preserves_receipt_and_conflict_envelope_binding() {
    let directory = tempfile::tempdir().unwrap();
    let home = world::open_with_notice_transport(directory.path(), Arc::new(Receiver));
    let scope_principal = world::local_principal()
        .admit(home.installed_schema(), home.clock().clone())
        .unwrap();
    let operation = home
        .installed_schema()
        .installed_operation(SendNoticeOperation::reference())
        .unwrap();
    let original = home
        .local_session(world::local_principal(), home.clock())
        .unwrap()
        .run(SendNotice {
            document: 1,
            revision: 17,
        })
        .unwrap();
    let outbox = original
        .receipt()
        .dispatch_outbox()
        .expect("notice published an inbound source");
    let token = *outbox.correlation().bytes();
    drop(original);
    let source = Arc::new(PinnedMessages::new(token));
    let handle = home
        .inbound()
        .install_with_completion(&operation, source.clone(), move |_, claims, scope| {
            let revision = u64::from_be_bytes(claims.payload.as_slice().try_into().ok()?);
            Some((
                scope_principal.authenticate_local(scope).ok()?,
                world::ChangeDocument {
                    document: 1,
                    revision,
                },
                71,
            ))
        })
        .unwrap();
    let router = WorthHttpRouter::builder()
        .with_inbound_verifier::<SendNoticeOperation>(handle)
        .route_inbound_with_responder::<SendNoticeOperation>(Method::POST, "/reply", encode)
        .allow_unauthenticated()
        .route_inbound::<SendNoticeOperation>(Method::POST, "/default-reply")
        .allow_unauthenticated()
        .build()
        .unwrap();
    let server = world::Server::builder(home, router).build().unwrap();
    let (mut client, _) = Client::duplex(&server, Protocol::H2, 41).await;

    let refused = client
        .send(request("POST", "/reply", None, "unsigned"))
        .await
        .unwrap();
    assert_eq!(refused.code, StatusCode::NOT_FOUND);
    assert_eq!(
        refused.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );

    for (envelope, status) in source
        .envelopes
        .iter()
        .zip([StatusCode::OK, StatusCode::CONFLICT])
    {
        let response = client
            .send(request(
                "POST",
                "/reply",
                None,
                Bytes::copy_from_slice(envelope),
            ))
            .await
            .unwrap();
        assert_eq!(response.code, status, "{response:?}");
        assert_eq!(
            response.headers[header::CONTENT_TYPE],
            "application/octet-stream"
        );
        assert_eq!(&response.body[..32], &MESSAGE);
        assert_eq!(&response.body[32..], digest(&SHA256, envelope).as_ref());
    }
    let default = client
        .send(request(
            "POST",
            "/default-reply",
            None,
            Bytes::copy_from_slice(&source.envelopes[1]),
        ))
        .await
        .unwrap();
    assert_eq!(default.code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        default.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    drop(client);
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();

    let reopened = world::open_with_notice_transport(directory.path(), Arc::new(Receiver));
    let reader = reopened
        .local_session(world::local_principal(), reopened.clock())
        .unwrap();
    let rows = reader.query(ReadDocument { document: 1 }).unwrap();
    assert_eq!(
        rows[0].revision, 17,
        "the conflicting envelope could not publish a second edit"
    );
}

#[test]
fn custom_inbound_responder_requires_an_installed_verifier() {
    let result = WorthHttpRouter::<DocumentSchema, Documents>::builder()
        .route_inbound_with_responder::<SendNoticeOperation>(Method::POST, "/reply", encode)
        .allow_unauthenticated()
        .build();
    assert!(matches!(
        result,
        Err(HttpRouteBuildError::MissingInboundVerifier)
    ));
}

fn encode(outcome: HttpInboundOutcome<'_>) -> Result<HttpResponse, ProblemDetails> {
    let (status, message, digest) = match outcome {
        HttpInboundOutcome::Receipt(receipt) => {
            assert_eq!(
                receipt.posture(),
                WorthQueryInboundReceiptPosture::Performed
            );
            (
                StatusCode::OK,
                receipt.message_identity(),
                receipt.envelope_digest(),
            )
        }
        HttpInboundOutcome::PermanentDenial(denial) => (
            StatusCode::CONFLICT,
            denial.message_identity(),
            denial.envelope_digest(),
        ),
    };
    Ok(Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Full::new(Bytes::from(
            [message.as_slice(), digest.as_slice()].concat(),
        )))
        .unwrap())
}

struct Receiver;
impl WorthQueryExternalEffectTransport for Receiver {
    fn dispatch(
        &self,
        _: WorthQueryExternalDispatchRequest<'_>,
    ) -> WorthQueryExternalTransportOutcome {
        WorthQueryExternalTransportOutcome::Acknowledged
    }
}

/// This fixture trusts two exact messages for the original outbox. A caller
/// cannot select claims by changing the correlation or payload on the wire.
struct PinnedMessages {
    protocol: BoundaryProtocolIdentity,
    envelopes: [Vec<u8>; 2],
    issued: u64,
    token: [u8; 32],
}

impl PinnedMessages {
    fn new(token: [u8; 32]) -> Self {
        Self {
            protocol: BoundaryProtocolIdentity::new(PROTOCOL),
            envelopes: [17_u64, 31]
                .map(|revision| [token.as_slice(), revision.to_be_bytes().as_slice()].concat()),
            issued: SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs(),
            token,
        }
    }
}

impl WorthQueryInboundOccurrenceVerifier for PinnedMessages {
    fn audience(&self) -> &str {
        "test-document-service"
    }
    fn source_identity(&self) -> &str {
        SOURCE
    }
    fn protocol_identity(&self) -> &BoundaryProtocolIdentity {
        &self.protocol
    }
    fn protocol_version(&self) -> BoundaryProtocolVersion {
        BoundaryProtocolVersion::new(1)
    }

    fn verify(
        &self,
        envelope: &[u8],
        now: u64,
        work: NonZeroU64,
    ) -> Result<WorthQueryInboundOccurrenceClaims, WorthQueryInboundVerificationDenial> {
        use WorthQueryInboundVerificationDenial as Denial;
        if work.get() < 1024 {
            return Err(Denial::WorkExhausted);
        }
        if !self
            .envelopes
            .iter()
            .any(|pinned| pinned.as_slice() == envelope)
        {
            return Err(Denial::AuthenticationFailed);
        }
        let expires = self.issued + 30;
        if !(self.issued..expires).contains(&now) {
            return Err(Denial::Expired);
        }
        Ok(WorthQueryInboundOccurrenceClaims {
            audience: self.audience().into(),
            source_identity: SOURCE.into(),
            key_epoch: 1,
            message_identity: MESSAGE,
            signed_meaning_digest: digest(&SHA256, envelope).as_ref().try_into().unwrap(),
            issued_at_unix_seconds: self.issued,
            expires_at_unix_seconds: expires,
            protocol_identity: self.protocol.clone(),
            protocol_version: self.protocol_version(),
            correlation_family: FAMILY.into(),
            correlation_token: self.token,
            payload: envelope[32..].to_vec(),
        })
    }
}
