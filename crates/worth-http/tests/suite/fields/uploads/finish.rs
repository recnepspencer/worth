use super::*;
use crate::suite::{bank::Stalled, transport};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;
use worth_query_decl::{decode_admitted, DecodeBudget};
use worth_query_host::StagedBlobId;

fn staged(token: &str) -> Test<StagedBlobId> {
    let bytes = BASE.decode(token)?;
    let (id, _) = bytes.split_last_chunk::<32>().ok_or("tag")?;
    Ok(decode_admitted(id, DecodeBudget::STORED)?)
}

fn pipelined_finishes(w: &World) -> Test<Vec<u8>> {
    let mut wire = Vec::new();
    for n in 1..=6u8 {
        let token = create(w)?;
        exchange(w, &append(&token, 0, "append", &vec![n; CHUNK]), 204)?;
        wire.extend(append(&token, CHUNK, "finish", &[]));
    }
    Ok(wire)
}

#[test]
fn pipelined_finishes_share_one_verification_per_turn() -> Test {
    let w = world()?;
    let wire = pipelined_finishes(&w)?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let mut rest = wire.as_slice();
    for turn in 1..=6 {
        let mut reply = Vec::new();
        let before = w.home.media_counters();
        let p = r.step(id, rest, &mut reply)?;
        let read = w.home.media_counters().since(&before).read_bytes;
        assert!(
            (65536..131072).contains(&read),
            "turn {turn} read {read} bytes"
        );
        assert!(reply.starts_with(b"HTTP/1.1 204 "));
        assert!(split(&reply)?.1.is_empty());
        assert!(p.consumed > 0 && !p.closed);
        rest = rest.split_at(p.consumed).1;
        assert_eq!(p.needs_step, turn < 6);
    }
    assert!(rest.is_empty());
    assert_eq!(split(&get(&w, "", 200)?)?.1, vec![6; CHUNK]);
    Ok(())
}

#[test]
fn tls_drains_pipelined_finishes_before_consuming_more_ciphertext() -> Test {
    let w = world()?;
    let mut wire = pipelined_finishes(&w)?;
    let token = create(&w)?;
    let data = vec![7; CHUNK];
    wire.extend(append(&token, 0, "append", &data));

    let (tls, config) = transport::configs()?;
    let mut r = w.server.reactor()?;
    let id = r.connect(Some(&tls))?;
    let mut client = rustls::ClientConnection::new(config, "localhost".try_into()?)?;
    transport::exchange(&mut r, id, &mut client)?;
    let mut encrypted = Vec::new();
    for block in wire.chunks(16384) {
        client.writer().write_all(block)?;
        while client.wants_write() {
            assert_ne!(client.write_tls(&mut encrypted)?, 0);
        }
    }

    // Offer the entire remaining ciphertext even on verification turns.
    let mut rest = encrypted.as_slice();
    let mut response = Vec::new();
    let mut deferred = 0;
    for _ in 0..32 {
        let p = r.step(id, rest, &mut response)?;
        assert!(!p.closed);
        if !rest.is_empty() && p.consumed == 0 {
            assert!(p.needs_step);
            deferred += 1;
        }
        rest = rest.split_at(p.consumed).1;
        if rest.is_empty() && !p.needs_step && !p.wants_write {
            break;
        }
    }
    assert!(rest.is_empty() && deferred >= 5);
    let mut records = response.as_slice();
    let mut replies = Vec::new();
    while !records.is_empty() {
        assert_ne!(client.read_tls(&mut records)?, 0);
        let n = client.process_new_packets()?.plaintext_bytes_to_read();
        client
            .reader()
            .take(u64::try_from(n)?)
            .read_to_end(&mut replies)?;
    }
    let mut remaining = replies.as_slice();
    for _ in 0..6 {
        let (head, next) = split(remaining)?;
        assert!(head.starts_with("HTTP/1.1 204 "));
        remaining = next;
    }
    assert!(remaining.starts_with(b"HTTP/1.1 204 "));
    assert_eq!(header(remaining, "Upload-Offset: ")?, CHUNK.to_string());
    assert!(split(remaining)?.1.is_empty());
    exchange(&w, &append(&token, CHUNK, "finish", b""), 204)?;
    assert_eq!(split(&get(&w, "", 200)?)?.1, data);
    Ok(())
}

#[test]
fn the_listener_requeues_verification_without_another_client_write() -> Test {
    let w = world()?;
    let token = create(&w)?;
    let data = vec![3; 6 * CHUNK];
    exchange(&w, &append(&token, 0, "append", &data), 204)?;
    let mut wire = append(&token, data.len(), "finish", b"tail");
    wire.extend(request("GET", "/file", "owner", "Range: bytes=-4\r\n", b""));
    let (tls, config) = transport::configs()?;
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let addr = listener.local_addr()?;
    let r = w.server.reactor()?;
    let client = || -> Test<(String, [u8; 4])> {
        let sock = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
        sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        sock.set_write_timeout(Some(Duration::from_secs(5)))?;
        let conn = rustls::ClientConnection::new(config, "localhost".try_into()?)?;
        let mut stream = rustls::StreamOwned::new(conn, sock);
        stream.write_all(&wire)?;
        stream.flush()?;
        let mut reader = BufReader::new(stream);
        let mut heads = String::new();
        for _ in 0..2 {
            loop {
                match reader.read_line(&mut heads)? {
                    0 => return Err("incomplete reply".into()),
                    2 if heads.ends_with("\r\n\r\n") => break,
                    _ => {}
                }
            }
        }
        let mut tail = [0; 4];
        reader.read_exact(&mut tail)?;
        Ok((heads, tail))
    };
    let (heads, tail) = std::thread::scope(|scope| -> Test<_> {
        let server = scope.spawn(move || r.serve(listener, &tls));
        let result = client();
        w.server.begin_drain();
        server.join().map_err(|_| "listener failed")??;
        result
    })?;
    assert!(heads.starts_with("HTTP/1.1 204 "));
    assert!(heads.contains("\r\n\r\nHTTP/1.1 206 "));
    assert_eq!(&tail, b"tail");
    Ok(())
}

fn check_completion(w: &World, token: &str, expired: bool) -> Test {
    let headers = format!("Upload-Token: {token}\r\n");
    let finish = format!("{headers}Upload-Operation: finish\r\nUpload-Offset: 0\r\n");
    for (method, fields) in [("GET", &headers), ("POST", &finish)] {
        let body = if method == "POST" {
            b"landed".as_slice()
        } else {
            b""
        };
        let input = |who| request(method, "/file", who, fields, body);
        let denied = exchange(w, &input("viewer"), 404)?;
        if expired {
            assert_eq!(exchange(w, &input("owner"), 404)?, denied);
        } else {
            let reply = exchange(w, &input("owner"), 503)?;
            let problem: serde_json::Value = serde_json::from_slice(split(&reply)?.1)?;
            assert_eq!(
                problem.get("code").and_then(serde_json::Value::as_str),
                Some("REL_UPLOAD_FINISHED")
            );
            assert_eq!(
                problem.get("retryable"),
                Some(&serde_json::Value::Bool(true))
            );
        }
    }
    let viewer = w.home.session(w.viewer)?;
    let denied = viewer.blobs().upload_offset(staged(token)?);
    assert!(matches!(denied, Err(e) if e.spec().code == "STORE_LEASE_MISSING"));
    Ok(())
}

#[test]
fn finished_tickets_survive_lost_acknowledgements_until_expiry() -> Test {
    let disk = RamDisk::new();
    let w = open(&disk, 1, true)?;
    let pending = create(&w)?;
    let attached = create(&w)?;
    let mut writer = w.home.session(w.owner)?.blobs().resume(staged(&pending)?)?;
    writer.push(b"awaiting attachment")?;
    writer.commit()?;
    {
        let mut r = w.server.reactor()?;
        let id = r.connect(None)?;
        let p = r.step(id, &append(&attached, 0, "finish", b"landed"), &mut Stalled)?;
        assert!(p.wants_write);
        r.disconnect(id);
    }
    assert_eq!(split(&get(&w, "", 200)?)?.1, b"landed");
    for token in [&attached, &pending] {
        check_completion(&w, token, false)?;
    }
    let (owner, viewer, vault) = (w.owner, w.viewer, w.vault);
    drop(w);
    disk.crash();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(42)));
    let (home, issuer) = database_at(RamMedia::new(&disk), 1, true, clock.clone())?;
    let w = make(home, owner, viewer, vault, issuer, MAIN)?;
    for token in [&pending, &attached] {
        check_completion(&w, token, false)?;
    }
    assert_eq!(split(&get(&w, "", 200)?)?.1, b"landed");
    clock.advance(Duration::from_secs(86400))?;
    for token in [&pending, &attached] {
        check_completion(&w, token, true)?;
    }
    Ok(())
}

#[test]
fn listener_delivers_stale_offset_refusal_with_upload_still_in_flight() -> Test {
    let w = world()?;
    let token = create(&w)?;
    let wire = append(&token, CHUNK, "finish", &vec![1; CHUNK]);
    let (tls, config) = transport::configs()?;
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let addr = listener.local_addr()?;
    let reactor = w.server.reactor()?;
    let client = || -> Test {
        for _ in 0..4 {
            let socket = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
            socket.set_read_timeout(Some(Duration::from_secs(5)))?;
            socket.set_write_timeout(Some(Duration::from_secs(5)))?;
            let conn = rustls::ClientConnection::new(config.clone(), "localhost".try_into()?)?;
            let mut stream = rustls::StreamOwned::new(conn, socket);
            stream.write_all(&wire)?;
            stream.flush()?;
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            let mut length = None;
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 {
                    return Err("incomplete refusal".into());
                }
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = Some(value.trim().parse::<usize>()?);
                }
            }
            let mut body = vec![0; length.ok_or("missing length")?];
            reader.read_exact(&mut body)?;
            let problem: serde_json::Value = serde_json::from_slice(&body)?;
            assert_eq!(
                problem.get("code").and_then(serde_json::Value::as_str),
                Some("UPLOAD_OFFSET")
            );
        }
        Ok(())
    };
    std::thread::scope(|scope| -> Test {
        let server = scope.spawn(move || reactor.serve(listener, &tls));
        let result = client();
        w.server.begin_drain();
        server.join().map_err(|_| "listener failed")??;
        result
    })
}
