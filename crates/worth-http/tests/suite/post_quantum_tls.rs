use super::{bank::*, transport::*};
use rustls::{
    crypto::{aws_lc_rs, CryptoProvider},
    CipherSuite, ClientConfig, ClientConnection, NamedGroup,
};
use std::sync::Arc;
use worth_http::*;

fn offering(adjust: impl FnOnce(&mut CryptoProvider)) -> CryptoProvider {
    let mut provider = aws_lc_rs::default_provider();
    adjust(&mut provider);
    provider
}

/// What the handshake settled on, or None when the server ended it.
fn negotiate(
    r: &mut Reactor<'_, Bank>,
    tls: &TlsConfig,
    client: &Arc<ClientConfig>,
) -> Test<Option<(NamedGroup, CipherSuite)>> {
    let id = r.connect(Some(tls))?;
    let mut client = ClientConnection::new(client.clone(), "localhost".try_into()?)?;
    for _ in 0..8 {
        let (mut request, mut response) = (Vec::new(), Vec::new());
        while client.wants_write() {
            client.write_tls(&mut request)?;
        }
        match r.step(id, &request, &mut response) {
            Ok(_) => {}
            Err(Error::Transport) => {
                r.disconnect(id);
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        }
        let mut input = response.as_slice();
        while !input.is_empty() {
            assert_ne!(client.read_tls(&mut input)?, 0);
            client.process_new_packets()?;
        }
        if !client.is_handshaking() && !client.wants_write() {
            r.disconnect(id);
            let group = client.negotiated_key_exchange_group().ok_or("no group")?;
            let suite = client.negotiated_cipher_suite().ok_or("no suite")?;
            return Ok(Some((group.name(), suite.suite())));
        }
    }
    Err("the handshake neither finished nor failed".into())
}

#[test]
fn a_post_quantum_only_listener_refuses_what_the_default_listener_serves() -> Test {
    let world = open()?;
    let mut r = world.server.reactor()?;
    let (chain, key, roots) = identity()?;
    let preferred = TlsConfig::new(chain.clone(), key.clone_key())?;
    let required = TlsConfig::post_quantum_only(chain, key)?;
    let hybrid = (
        NamedGroup::X25519MLKEM768,
        CipherSuite::TLS13_AES_256_GCM_SHA384,
    );

    let full = client_config(offering(|_| ()), roots.clone())?;
    assert_eq!(negotiate(&mut r, &required, &full)?, Some(hybrid));

    let classical_exchange = offering(|p| p.kx_groups = vec![aws_lc_rs::kx_group::X25519]);
    let shorter_cipher = offering(|p| {
        p.cipher_suites = vec![aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256];
    });
    for (provider, served) in [
        (classical_exchange, (NamedGroup::X25519, hybrid.1)),
        (
            shorter_cipher,
            (hybrid.0, CipherSuite::TLS13_AES_128_GCM_SHA256),
        ),
    ] {
        let client = client_config(provider, roots.clone())?;
        assert_eq!(negotiate(&mut r, &preferred, &client)?, Some(served));
        assert_eq!(negotiate(&mut r, &required, &client)?, None);
    }
    Ok(())
}
