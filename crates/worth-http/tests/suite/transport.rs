use super::bank::*;
use rustls::{
    pki_types::PrivatePkcs8KeyDer, ClientConfig, ClientConnection, NamedGroup, RootCertStore,
};
use std::{
    io::{Read, Write},
    sync::Arc,
};
use worth_http::*;

fn configs() -> Test<(TlsConfig, Arc<ClientConfig>)> {
    let identity = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
    let cert = identity.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
    let mut roots = RootCertStore::empty();
    roots.add(cert.clone())?;
    let mut client = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    client.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok((TlsConfig::new(vec![cert], key.into())?, Arc::new(client)))
}

fn exchange(r: &mut Reactor<'_, Bank>, id: ConnectionId, client: &mut ClientConnection) -> Test {
    for _ in 0..12 {
        if !client.wants_write() {
            return Ok(());
        }
        let mut out = Vec::new();
        client.write_tls(&mut out)?;
        for chunk in out.chunks(997) {
            let response = step(r, id, chunk)?;
            let mut input = response.as_slice();
            while !input.is_empty() {
                assert_ne!(client.read_tls(&mut input)?, 0);
                client.process_new_packets()?;
            }
        }
    }
    Err("TLS exchange failed to quiesce".into())
}

fn park(r: &mut Reactor<'_, Bank>, tls: &TlsConfig, config: &Arc<ClientConfig>) -> Test {
    let id = r.connect(Some(tls))?;
    let mut client = ClientConnection::new(config.clone(), "localhost".try_into()?)?;
    exchange(r, id, &mut client)?;
    assert_eq!(
        client.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    assert_eq!(
        client.negotiated_key_exchange_group().map(|g| g.name()),
        Some(NamedGroup::X25519MLKEM768)
    );
    let mut plain = [0u8; 4096];
    client.writer().write_all(&upgrade())?;
    exchange(r, id, &mut client)?;
    let n = client.reader().read(&mut plain)?;
    assert!(plain
        .get(..n)
        .is_some_and(|p| p.starts_with(b"HTTP/1.1 101 ")));
    client.writer().write_all(&binary(&subscribe())?)?;
    exchange(r, id, &mut client)?;
    let n = client.reader().read(&mut plain)?;
    let data = plain.get(..n).ok_or("oversize")?;
    assert!(matches!(
        WorthBin::decode(payload(data)?)?,
        WorthFrame::Reset { .. }
    ));
    Ok(())
}

#[test]
fn parked_hybrid_tls_subscribers_retain_at_most_three_kib_each() -> Test {
    let world = open()?;
    let mut r = world.server.reactor()?;
    let (tls, config) = configs()?;
    // Charge the slab separately and keep one shared live slot warm.
    let ids = (0..32)
        .map(|_| r.connect(None))
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        r.disconnect(id);
    }
    park(&mut r, &tls, &config)?;
    const COUNT: usize = 16;
    let mut outcome = Ok(());
    let stats = allocation_counter::measure(|| {
        outcome = (0..COUNT).try_for_each(|_| park(&mut r, &tls, &config));
    });
    outcome?;
    let heap = usize::try_from(stats.bytes_current)?.div_ceil(COUNT);
    let slab = r.parked_bytes();
    writeln!(
        std::io::stderr(),
        "Parked bytes = {slab} slab + {heap} heap"
    )?;
    assert!(slab + heap <= 3072, "{slab} + {heap} exceeds 3 KiB");
    Ok(())
}

#[test]
fn a_fragmented_text_subscription_allows_interleaved_ping_and_rejects_unmasked_data() -> Test {
    let world = open()?;
    let mut r = world.server.reactor()?;
    let id = r.connect(None)?;
    step(&mut r, id, &upgrade())?;
    let data = serde_json::to_vec(&subscribe())?;
    let (a, b) = data.split_at(data.len() / 2);
    for byte in masked(1, a)? {
        assert!(step(&mut r, id, &[byte])?.is_empty());
    }
    assert_eq!(step(&mut r, id, &masked(0x89, b"ok")?)?, b"\x8a\x02ok");
    let out = step(&mut r, id, &masked(0x80, b)?)?;
    assert!(out.starts_with(&[0x81]));
    assert!(out.windows(5).any(|w| w == b"Reset"));
    let mut close = Vec::new();
    assert!(r.step(id, &[0x82, 0], &mut close)?.closed);
    assert_eq!(close, b"\x88\x02\x03\xea");
    Ok(())
}

#[test]
fn frame_limit_counts_the_version_and_tag_and_rejects_trailing_data() -> Test {
    let frame = WorthFrame::BlobChunk(vec![0; MAX_FRAME_BYTES - 2].into());
    let bytes = WorthBin::encode(&frame)?;
    assert_eq!(WorthBin::decode(&bytes)?, frame);
    assert!(WorthBin::encode(&WorthFrame::BlobChunk(vec![0; MAX_FRAME_BYTES - 1].into())).is_err());
    assert!(WorthBin::decode(&[1, 9, 0]).is_err());
    Ok(())
}
