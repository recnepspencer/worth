//! Independent TLS peer, so malformed input reaches the server's decoder.
use super::*;
use rustls::{pki_types::PrivatePkcs8KeyDer, ClientConfig, ClientConnection, RootCertStore};
use std::io::{Read, Write};

fn frame(body: &[u8]) -> Test<Vec<u8>> {
    Ok([u16::try_from(body.len())?.to_be_bytes().as_slice(), body].concat())
}

fn raw(w: &World, server: &mut Server, message: &[u8]) -> Test<Vec<u8>> {
    let mut roots = RootCertStore::empty();
    roots.add(w.server.cert.clone())?;
    let mut config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_client_auth_cert(
        vec![w.client.cert.clone()],
        PrivatePkcs8KeyDer::from(w.client.key.clone()).into(),
    )?;
    config.alpn_protocols = vec![b"worth/1".to_vec()];
    let mut c = ClientConnection::new(Arc::new(config), "localhost".try_into()?)?;
    let id = server.connect()?;
    let mut exchange = |c: &mut ClientConnection| -> Test {
        let mut req = Vec::new();
        while c.wants_write() {
            c.write_tls(&mut req)?;
        }
        let mut response = Vec::new();
        for chunk in req.chunks(1024) {
            server.step(id, chunk, Some(&mut response))?;
        }
        let mut rest = response.as_slice();
        while !rest.is_empty() {
            c.read_tls(&mut rest)?;
            c.process_new_packets()?;
        }
        Ok(())
    };
    exchange(&mut c)?;
    c.writer()
        .write_all(&frame(b"\x01\x10\x00\x0bcell.health")?)?;
    exchange(&mut c)?;
    let mut buf = [0; 512];
    assert!(c.reader().read(&mut buf)? > 0);
    c.writer().write_all(message)?;
    exchange(&mut c)?;
    let n = c.reader().read(&mut buf)?;
    Ok(buf.get(..n).ok_or("bad length")?.to_vec())
}

#[test]
fn exact_receipt_and_refusal_of_invalid_lengths_tags_and_columns() -> Test {
    let w = World::new()?;
    let mut server = w.server(b"worker")?;
    let report = |seq: u64, bytes: &[u8], extra: &[u8]| -> Test<Vec<u8>> {
        frame(
            &[
                b"\x01\x11\x00\x0bcell.health".as_slice(),
                &seq.to_be_bytes(),
                &u16::try_from(bytes.len())?.to_be_bytes(),
                bytes,
                extra,
            ]
            .concat(),
        )
    };
    let value = Health(42).encode_report()?;
    let trailing = [value.as_slice(), &[0]].concat();
    for malformed in [
        report(0, &value, &[])?,
        report(1, &value, &[8])?,
        report(1, &trailing, &[])?,
        report(1, &[0; 17], &[])?,
        report(1, &[0; 12], &[])?,
        frame(b"\x01\x11\xff\xff")?,
        frame(b"\x01\x12\x01")?,
        // Canonical server-only responses.
        frame(b"\x01\x09")?,
        frame(b"\x01\x12\x00\x00\x00\x00\x00\x00\x00\x01\x01")?,
        vec![0x40, 0x00],
        vec![0, 1],
    ] {
        let error = raw(&w, &mut server, &malformed)
            .err()
            .ok_or("invalid report acknowledged")?;
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::Invalid | Error::Unauthorized)
        ));
        assert_eq!(w.read()?, ObservedValue::Absent);
    }
    // Unassigned WorthBin tags retain the codec's refusal.
    let unknown = raw(&w, &mut server, &frame(b"\x01\xff")?)
        .err()
        .ok_or("unknown tag accepted")?;
    assert!(matches!(
        unknown.downcast_ref::<Error>(),
        Some(Error::Edge(worth_http::Error::Invalid))
    ));
    assert_eq!(w.read()?, ObservedValue::Absent);
    for (seq, code) in [(2, 1), (2, 2), (1, 3)] {
        let reply = raw(&w, &mut server, &report(seq, &value, &[])?)?;
        assert_eq!(
            reply,
            [[0, 11, 1, 18].as_slice(), &seq.to_be_bytes(), &[code]].concat()
        );
    }
    Ok(())
}
