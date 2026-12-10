//! TLS 1.3 key exchange is hybrid post-quantum by default: a default
//! client and server agree on X25519MLKEM768, a classical-only client
//! falls back under `HybridPreferred`, and `PostQuantumRequired` refuses
//! that client's handshake outright.

use http::{Method, StatusCode};
use rustls::crypto::aws_lc_rs::{default_provider, kx_group};
use rustls::crypto::CryptoProvider;
use rustls::NamedGroup;
use worth_http::PqTlsPolicy;

use super::fixture::{ledger_hook, router, world};
use super::wire::{serve, Client};

fn classical_only() -> CryptoProvider {
    CryptoProvider {
        kx_groups: vec![kx_group::X25519],
        ..default_provider()
    }
}

#[tokio::test]
async fn a_default_client_and_server_negotiate_x25519_mlkem768() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::default()).await;
    let mut client = served.connect(None).await;
    assert_eq!(client.group, Some(NamedGroup::X25519MLKEM768));
    let filed = client
        .send(
            Method::POST,
            "/tickets",
            &[("authorization", "Bearer alice-token")],
            b"rent 10",
        )
        .await;
    assert_eq!(filed.status, StatusCode::OK, "{}", filed.text());
}

#[tokio::test]
async fn hybrid_preferred_falls_back_to_x25519_for_a_classical_client() {
    let world = world();
    let served = serve(&world, router(ledger_hook()), PqTlsPolicy::HybridPreferred).await;
    let config = served.pki.client(classical_only(), None);
    let mut client = Client::connect(&served.handle, config).await.unwrap();
    assert_eq!(client.group, Some(NamedGroup::X25519));
    let filed = client
        .send(
            Method::POST,
            "/tickets",
            &[("authorization", "Bearer alice-token")],
            b"rent 10",
        )
        .await;
    assert_eq!(filed.status, StatusCode::OK);
}

#[tokio::test]
async fn post_quantum_required_refuses_a_classical_only_client() {
    let world = world();
    let served = serve(
        &world,
        router(ledger_hook()),
        PqTlsPolicy::PostQuantumRequired,
    )
    .await;
    let config = served.pki.client(classical_only(), None);
    assert!(
        Client::connect(&served.handle, config).await.is_err(),
        "a classical-only handshake fails"
    );
    let hybrid = served.connect(None).await;
    assert_eq!(hybrid.group, Some(NamedGroup::X25519MLKEM768));
}
