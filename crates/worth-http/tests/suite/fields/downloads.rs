use super::*;
use std::{
    io::{self, Write},
    time::Duration,
};

#[test]
fn validators_precede_single_ranges_and_follow_disclosure() -> Test {
    let w = world()?;
    let hidden = |extra: &str| exchange(&w, &request("GET", "/file", "viewer", extra, b""), 404);
    let absent = hidden("Range: bytes=500-\r\nIf-None-Match: *\r\n")?;
    post(&w, b"0123456789")?;
    let whole = get(&w, "", 200)?;
    let tag = header(&whole, "ETag: ")?;
    assert_eq!(split(&whole)?.1, b"0123456789");
    assert_eq!(
        hidden(&format!("Range: bytes=500-\r\nIf-None-Match: {tag}\r\n"))?,
        absent
    );
    assert_eq!(hidden("Range: bytes=1-3\r\n")?, absent);
    assert_eq!(
        exchange(&w, &request("GET", "/other", "owner", "", b""), 404)?,
        absent
    );
    for (spec, bytes, interval) in [
        ("2-5", "2345", "2-5"),
        ("7-", "789", "7-9"),
        ("-2", "89", "8-9"),
        ("9-45", "9", "9-9"),
        ("-999", "0123456789", "0-9"),
    ] {
        let reply = get(&w, &format!("Range: bytes={spec}\r\n"), 206)?;
        assert_eq!(split(&reply)?.1, bytes.as_bytes());
        assert_eq!(header(&reply, "ETag: ")?, tag);
        assert_eq!(header(&reply, "Content-Length: ")?, bytes.len().to_string());
        assert_eq!(
            header(&reply, "Content-Range: ")?,
            format!("bytes {interval}/10")
        );
    }
    for spec in ["10-", "6-4", "-0", "0-1,3-4", "+1-", "-", "1--2"] {
        let reply = get(&w, &format!("Range: bytes={spec}\r\n"), 416)?;
        assert_eq!(header(&reply, "Content-Range: ")?, "bytes */10");
        assert!(split(&reply)?.1.is_empty());
    }
    for tags in ["*".to_owned(), format!("\"old\", W/{tag}")] {
        let reply = get(
            &w,
            &format!("If-None-Match: {tags}\r\nRange: bytes=10-\r\n"),
            304,
        )?;
        assert_eq!(header(&reply, "ETag: ")?, tag);
        assert!(split(&reply)?.1.is_empty());
        assert!(header(&reply, "Content-Length: ").is_err());
    }
    post(&w, b"abcdefghij")?;
    let changed = get(
        &w,
        &format!("If-None-Match: {tag}\r\nIf-Range: {tag}\r\nRange: bytes=0-1\r\n"),
        200,
    )?;
    assert_ne!(header(&changed, "ETag: ")?, tag);
    assert_eq!(split(&changed)?.1, b"abcdefghij");
    post(&w, b"")?;
    assert_eq!(
        header(&get(&w, "Range: bytes=-1\r\n", 416)?, "Content-Range: ")?,
        "bytes */0"
    );
    Ok(())
}

struct Window {
    out: Vec<u8>,
    remaining: usize,
}

impl Write for Window {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = bytes.len().min(self.remaining);
        self.out.extend_from_slice(bytes.split_at(n).0);
        self.remaining -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn work_branch(w: &World) -> Test<World> {
    let branch = w.home.session(w.owner)?.branches().create("work")?;
    make(
        w.home.clone(),
        w.owner,
        w.viewer,
        w.vault,
        FreshAuthIssuer::new(Auth),
        branch,
    )
}

#[test]
fn a_named_branch_isolates_multipart_uploads_from_main() -> Test {
    let w = world()?;
    let fork = work_branch(&w)?;
    post(&fork, b"branch-only")?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .blob_staging_leases,
        0
    );
    assert_eq!(split(&get(&fork, "", 200)?)?.1, b"branch-only");
    get(&w, "", 404)?;
    Ok(())
}

#[test]
fn a_partial_download_owns_the_last_gc_pin_through_its_final_byte() -> Test {
    let w = world()?;
    let owner = w.home.session(w.owner)?;
    let data: Vec<_> = (0..=255u8).cycle().take(196_611).collect();
    post(&w, &data)?;
    let fork = work_branch(&w)?;
    // Leave the named branch as the sole durable owner. Undo the upload
    // and displace its redo history with an unrelated one-step line.
    owner.history().undo(&owner.branch_head()?)?;
    owner
        .act(Run::fresh(w.owner, Edit {}), |d, _| {
            d.insert(Vault {
                number: 2,
                file: None,
                other: None,
                pin: None,
            })
        })?
        .executed()?;
    owner.history().undo(&owner.branch_head()?)?;
    get(&w, "", 404)?;
    let mut r = fork.server.reactor()?;
    let id = r.connect(None)?;
    let mut window = Window {
        out: Vec::new(),
        remaining: 3000,
    };
    let input = request("GET", "/file", "owner", "Range: bytes=42-\r\n", b"");
    let p = r.step(id, &input, &mut window)?;
    assert!(p.wants_write && p.queued_bytes <= 16_384);
    let (head, prefix) = split(&window.out)?;
    assert!(head.starts_with("HTTP/1.1 206 "));
    window.remaining = data.len() - 42 - prefix.len() - 1;
    owner.branches().delete("work")?;
    let sweep =
        || worth_query_ops::OpsHome::new(&w.home).reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    assert_eq!(sweep()?.objects_removed, 0);
    while window.remaining > 0 {
        let before = window.remaining;
        let p = r.step(id, &[], &mut window)?;
        assert!(p.wants_write && window.remaining < before);
        if window.remaining == 0 {
            assert_eq!(p.queued_bytes, 1);
        }
    }
    assert_eq!(sweep()?.objects_removed, 0);
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .blob_staging_leases,
        1
    );
    window.remaining = 1;
    assert!(!r.step(id, &[], &mut window)?.wants_write);
    assert_eq!(split(&window.out)?.1, data.get(42..).ok_or("range")?);
    assert_eq!(sweep()?.objects_removed, 1);
    Ok(())
}

#[test]
fn a_stalled_download_ends_when_its_session_expires_or_stops_standing() -> Test {
    let disk = RamDisk::new();
    let w = open(&disk, 1, true)?;
    post(&w, &[7; 50_000])?;
    let (owner, viewer, vault) = (w.owner, w.viewer, w.vault);
    drop(w);
    for credential in ["lapsing", "standing"] {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(42)));
        let (home, issuer) = database_at(RamMedia::new(&disk), 1, true, clock.clone())?;
        let w = make(home, owner, viewer, vault, issuer, MAIN)?;
        let mut r = w.server.reactor()?;
        let id = r.connect(None)?;
        let mut window = Window {
            out: Vec::new(),
            remaining: 3000,
        };
        let input = request("GET", "/file", credential, "", b"");
        assert!(r.step(id, &input, &mut window)?.wants_write);
        // A second is left, less than the ten a stalled write has.
        let second = Some(Duration::from_secs(1));
        assert_eq!(r.next_timeout()?, second, "{credential}");
        clock.advance(Duration::from_secs(1))?;
        assert_eq!(r.next_timeout()?, Some(Duration::ZERO), "{credential}");
        window.remaining = 1000;
        assert!(r.step(id, &[], &mut window)?.closed, "{credential}");
        assert_eq!(window.out.len(), 3000);
        drop(r);
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    }
    Ok(())
}

#[test]
fn multipart_and_range_share_the_unbuffered_tls_connection() -> Test {
    use super::super::transport;
    use std::io::Read;
    let w = world()?;
    let mut r = w.server.reactor()?;
    let (tls, config) = transport::configs()?;
    let id = r.connect(Some(&tls))?;
    let mut client = rustls::ClientConnection::new(config, "localhost".try_into()?)?;
    transport::exchange(&mut r, id, &mut client)?;
    let bytes: Vec<_> = (0..=255u8).cycle().take(70_000).collect();
    let upload = request(
        "POST",
        "/file",
        "owner",
        FORM,
        &[PART, &bytes, END].concat(),
    );
    for chunk in upload.chunks(16_000) {
        client.writer().write_all(chunk)?;
        transport::exchange(&mut r, id, &mut client)?;
    }
    let mut buf = [0; 512];
    let n = client.reader().read(&mut buf)?;
    assert!(buf.split_at(n).0.starts_with(b"HTTP/1.1 204 "));
    client.writer().write_all(&request(
        "GET",
        "/file",
        "owner",
        "Range: bytes=48888-\r\n",
        b"",
    ))?;
    transport::exchange(&mut r, id, &mut client)?;
    let mut response = Vec::new();
    loop {
        match client.reader().read(&mut buf) {
            Ok(0) => break,
            Ok(n) => response.extend_from_slice(buf.split_at(n).0),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(e.into()),
        }
    }
    assert!(response.starts_with(b"HTTP/1.1 206 "));
    assert_eq!(split(&response)?.1, bytes.split_at(48888).1);
    Ok(())
}

#[test]
fn fast_transfers_yield_to_a_small_request_between_turns() -> Test {
    let w = world()?;
    let mut reactor = w.server.reactor()?;
    let large = reactor.connect(None)?;
    let small = reactor.connect(None)?;
    let data = vec![42; 512 * 1024];
    let upload = request("POST", "/file", "owner", FORM, &[PART, &data, END].concat());
    let download = request("GET", "/file", "owner", "", b"");
    let query = request("GET", "/list", "owner", "", b"");
    for (input, sending) in [(&upload, true), (&download, false)] {
        let mut output = Vec::new();
        let mut rest = input.as_slice();
        let mut turns = 0;
        loop {
            let before = output.len();
            let p = reactor.step(large, rest, &mut output)?;
            let written = output.len() - before;
            assert!(p.consumed <= 128 * 1024 && written <= 128 * 1024);
            assert!(!p.closed && p.consumed + written > 0);
            rest = rest.split_at(p.consumed).1;
            turns += 1;
            if rest.is_empty() && !p.wants_write {
                break;
            }
            assert!(p.needs_step);
            let mut reply = Vec::new();
            assert_eq!(
                reactor.step(small, &query, &mut reply)?.consumed,
                query.len()
            );
            assert!(reply.starts_with(b"HTTP/1.1 200 "));
        }
        assert!(turns >= 4);
        if sending {
            assert!(output.starts_with(b"HTTP/1.1 204 "));
        } else {
            assert_eq!(split(&output)?.1, data);
        }
    }
    Ok(())
}
