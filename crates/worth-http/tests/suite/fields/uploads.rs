use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use worth_query_decl::lowering::BlobRef;

mod finish;

const CHUNK: usize = 65536;

#[test]
fn every_byte_may_split_a_chunk_size_header_or_boundary() -> Test {
    let w = world()?;
    let payload = b"\x00\xff\r\n--abc-x\r\r\n--ab\r\n--abc\r!\r\n--abcZ\r";
    let mut wire = format!("POST /file HTTP/1.1\r\nHost: files\r\nAuthorization: owner\r\n{FORM}Transfer-Encoding: chunked\r\n\r\n").into_bytes();
    for byte in [PART, payload, END].concat() {
        wire.extend_from_slice(&[b'1', 13, 10, byte, 13, 10]);
    }
    wire.extend_from_slice(b"0\r\n\r\n");
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let mut out = Vec::new();
    for byte in wire {
        assert!(out.is_empty());
        assert_eq!(r.step(id, &[byte], &mut out)?.consumed, 1);
    }
    assert!(out.starts_with(b"HTTP/1.1 204 "));
    assert_eq!(split(&get(&w, "", 200)?)?.1, payload);
    Ok(())
}

#[test]
fn malformed_oversized_and_disconnected_forms_never_publish() -> Test {
    let w = world()?;
    post(&w, b"original")?;
    for (body, status) in [
        ([PART, b"no terminator"].concat(), 400),
        ([PART, b"\r\n--abc\r\n", PART, END].concat(), 413),
        ([PART, b"\r\n--abc \t\r\n", PART, END].concat(), 413),
        ([PART, END, b"extra"].concat(), 400),
        ([b"--abc\r\n".as_slice(), &[b'A'; 513]].concat(), 431),
        (
            [
                b"--abc\r\nContent-Disposition: form-data; name=other\r\n\r\n".as_slice(),
                END,
            ]
            .concat(),
            400,
        ),
    ] {
        exchange(&w, &request("POST", "/file", "owner", FORM, &body), status)?;
    }
    let mut r = w.server.reactor()?;
    let mut out = Vec::new();
    let head = format!("POST /file HTTP/1.1\r\nHost: files\r\nAuthorization: owner\r\n{FORM}Content-Length: 67108865\r\n\r\n");
    let id = r.connect(None)?;
    assert_eq!(
        r.step(id, format!("{head}xx").as_bytes(), &mut out)?
            .consumed,
        head.len()
    );
    assert!(out.starts_with(b"HTTP/1.1 413 "));
    let id = r.connect(None)?;
    let form = request(
        "POST",
        "/file",
        "owner",
        FORM,
        &[PART, &vec![6; CHUNK], END].concat(),
    );
    let partial = form.split_at(form.len() - END.len()).0;
    assert_eq!(
        r.step(id, partial, &mut Vec::new())?.consumed,
        partial.len()
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .blob_staging_leases,
        1
    );
    r.disconnect(id);
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .blob_staging_leases,
        0
    );
    let denied = request(
        "POST",
        "/file",
        "viewer",
        FORM,
        &[PART, b"unwritable", END].concat(),
    );
    let mut refusal = Vec::new();
    let id = r.connect(None)?;
    assert_eq!(r.step(id, &denied, &mut refusal)?.consumed, denied.len());
    assert!(refusal.starts_with(b"HTTP/1.1 4"));
    let sweep =
        worth_query_ops::OpsHome::new(&w.home).reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(sweep.objects_removed, 1);
    assert_eq!(split(&get(&w, "", 200)?)?.1, b"original");
    Ok(())
}

fn peak(blocks: usize) -> Test<u64> {
    let w = world()?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    // Repeat a single deduplicated chunk so the RAM disk itself doesn't
    // retain the entire file. Include host batching and publication.
    let block = [b'X'; 16384];
    let len = PART.len() + blocks * block.len() + END.len();
    let head = format!("POST /file HTTP/1.1\r\nHost: files\r\nAuthorization: owner\r\n{FORM}Content-Length: {len}\r\n\r\n");
    let mut out = Vec::new();
    let mut result = Ok(());
    let stats = allocation_counter::measure(|| {
        result = [head.as_bytes(), PART]
            .into_iter()
            .chain(std::iter::repeat_n(block.as_slice(), blocks))
            .chain([END])
            .try_for_each(|bytes| {
                let p = r.step(id, bytes, &mut out)?;
                assert_eq!(p.consumed, bytes.len());
                Ok::<_, Error>(())
            });
    });
    result?;
    assert!(out.starts_with(b"HTTP/1.1 204 "));
    let last = get(&w, "Range: bytes=-1\r\n", 206)?;
    assert_eq!(
        header(&last, "Content-Range: ")?,
        format!(
            "bytes {0}-{0}/{1}",
            blocks * block.len() - 1,
            blocks * block.len()
        )
    );
    Ok(stats.bytes_max)
}

#[test]
fn streaming_memory_plateaus_at_the_store_batch_size() -> Test {
    let small = peak(256)?;
    let large = peak(2560)?;
    assert!(
        large < small + 1024 * 1024 && large < 10 * 1024 * 1024,
        "4 MiB: {small}, 40 MiB: {large}"
    );
    Ok(())
}

fn create(w: &World) -> Test<String> {
    let reply = exchange(
        w,
        &request(
            "POST",
            "/file",
            "owner",
            "Upload-Operation: create\r\n",
            b"",
        ),
        201,
    )?;
    assert_eq!(header(&reply, "Upload-Offset: ")?, "0");
    Ok(header(&reply, "Upload-Token: ")?.to_owned())
}

fn append(token: &str, offset: usize, op: &str, body: &[u8]) -> Vec<u8> {
    request(
        "POST",
        "/file",
        "owner",
        &format!("Upload-Operation: {op}\r\nUpload-Token: {token}\r\nUpload-Offset: {offset}\r\n"),
        body,
    )
}

#[test]
fn offsets_survive_drop_and_cold_reopen_but_short_tails_do_not() -> Test {
    let disk = RamDisk::new();
    let w = open(&disk, 1, true)?;
    let token = create(&w)?;
    let reply = exchange(&w, &append(&token, 0, "append", &vec![7; CHUNK + 77]), 204)?;
    assert_eq!(header(&reply, "Upload-Offset: ")?, "65536");
    exchange(&w, &append(&token, CHUNK + 77, "append", b"x"), 409)?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let unfinished = append(&token, CHUNK, "finish", &vec![9; CHUNK + 9]);
    let mut out = Vec::new();
    r.step(id, unfinished.split_at(unfinished.len() - 1).0, &mut out)?;
    assert!(out.is_empty());
    r.disconnect(id);
    drop(r);
    let (owner, viewer, vault) = (w.owner, w.viewer, w.vault);
    drop(w);
    disk.crash();
    let (home, issuer) = database(RamMedia::new(&disk), 1, true)?;
    let w = make(home, owner, viewer, vault, issuer, MAIN)?;
    let offset = format!("Upload-Token: {token}\r\n");
    assert_eq!(
        header(&get(&w, &offset, 204)?, "Upload-Offset: ")?,
        "131072"
    );
    get(&w, "", 404)?;
    exchange(&w, &append(&token, 2 * CHUNK, "finish", b"tail"), 204)?;
    get(&w, &offset, 503)?;
    let expected = [
        vec![7; CHUNK].as_slice(),
        vec![9; CHUNK].as_slice(),
        b"tail",
    ]
    .concat();
    assert_eq!(split(&get(&w, "", 200)?)?.1, expected);
    Ok(())
}

#[test]
fn only_the_bound_home_principal_and_field_can_finish() -> Test {
    let w = world()?;
    let other = open(&RamDisk::new(), 2, true)?;
    let token = create(&w)?;
    let local = create(&other)?;
    assert_ne!(token, local);
    let headers =
        format!("Upload-Token: {token}\r\nUpload-Operation: finish\r\nUpload-Offset: 0\r\n");
    let foreign = exchange(
        &other,
        &request("POST", "/file", "owner", &headers, b"foreign"),
        404,
    )?;
    for (path, who) in [("/other", "owner"), ("/file", "viewer")] {
        assert_eq!(
            exchange(&w, &request("POST", path, who, &headers, b"bad"), 404)?,
            foreign
        );
    }
    let mut changed = BASE.decode(&token)?;
    *changed.last_mut().ok_or("tag")? ^= 1;
    let fake = BlobRef::new([1; 32], [2; 32], 3);
    for bad in [BASE.encode(changed), BASE.encode(fake.to_bytes())] {
        assert_eq!(exchange(&w, &append(&bad, 0, "finish", b""), 404)?, foreign);
    }
    exchange(&w, &append(&token, 0, "finish", b"bound"), 204)?;
    assert_eq!(split(&get(&w, "", 200)?)?.1, b"bound");
    Ok(())
}

#[test]
fn chunk_sizes_are_charged_against_the_resumed_prefix_before_data() -> Test {
    let w = world()?;
    let token = create(&w)?;
    exchange(&w, &append(&token, 0, "append", &vec![3; CHUNK]), 204)?;
    let head = format!("POST /file HTTP/1.1\r\nHost: files\r\nAuthorization: owner\r\nTransfer-Encoding: chunked\r\nUpload-Operation: append\r\nUpload-Token: {token}\r\nUpload-Offset: {CHUNK}\r\n\r\n1\r\nx\r\n3ff0000\r\n");
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let mut out = Vec::new();
    let p = r.step(id, format!("{head}unused").as_bytes(), &mut out)?;
    assert!(p.closed && out.starts_with(b"HTTP/1.1 413 "));
    assert_eq!(p.consumed, head.len());
    let offset = get(&w, &format!("Upload-Token: {token}\r\n"), 204)?;
    assert_eq!(header(&offset, "Upload-Offset: ")?, "65536");
    Ok(())
}

#[test]
fn part_length_and_extension_headers_cannot_frame_the_file() -> Test {
    let w = world()?;
    let form = b"--abc\r\nContent-Disposition: form-data; name=file\r\nContent-Length: 1\r\nX-Custom: ignored\r\n\r\nwhole\r\n--abc--\r\n";
    exchange(&w, &request("POST", "/file", "owner", FORM, form), 204)?;
    assert_eq!(split(&get(&w, "", 200)?)?.1, b"whole");
    Ok(())
}

#[test]
fn delimiter_padding_may_split_at_every_byte_but_cannot_exceed_the_line_limit() -> Test {
    let w = world()?;
    let form =
        b"--abc \t \r\nContent-Disposition: form-data; name=file\r\n\r\nbody\r\n--abc--\t \t\r\n";
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let mut out = Vec::new();
    for byte in request("POST", "/file", "owner", FORM, form) {
        assert!(out.is_empty());
        r.step(id, &[byte], &mut out)?;
    }
    assert!(out.starts_with(b"HTTP/1.1 204 "));
    for start in [b"--abc".as_slice(), &[PART, b"other\r\n--abc--"].concat()] {
        exchange(
            &w,
            &request(
                "POST",
                "/file",
                "owner",
                FORM,
                &[start, &[b' '; 513]].concat(),
            ),
            431,
        )?;
    }
    assert_eq!(split(&get(&w, "", 200)?)?.1, b"body");
    Ok(())
}

#[test]
fn offsets_and_appends_never_read_back_the_durable_prefix() -> Test {
    let w = world()?;
    let token = create(&w)?;
    let query = format!("Upload-Token: {token}\r\n");
    let mut data = Vec::new();
    for n in 0..8u8 {
        let offset = data.len();
        let before = worth_query_ops::OpsHome::new(&w.home).media_counters();
        assert_eq!(
            header(&get(&w, &query, 204)?, "Upload-Offset: ")?,
            offset.to_string()
        );
        exchange(&w, &append(&token, offset + 1, "append", b"x"), 409)?;
        let block = vec![n; CHUNK];
        exchange(&w, &append(&token, offset, "append", &block), 204)?;
        let read = worth_query_ops::OpsHome::new(&w.home)
            .media_counters()
            .since(&before)
            .read_bytes;
        assert!(read < 65536, "read {read} bytes with prefix {offset}");
        data.extend_from_slice(&block);
    }
    // A finish verifies once, yielding between durable chunks. Hold
    // a pipelined query behind the action until publication completes.
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let other = r.connect(None)?;
    let query = request("GET", "/list", "owner", "", b"");
    let finish = append(&token, data.len(), "finish", b"end");
    let wire = [finish.as_slice(), &query].concat();
    let mut out = Vec::new();
    for at in 0..8 {
        let before = worth_query_ops::OpsHome::new(&w.home).media_counters();
        let p = r.step(id, if at == 0 { &wire } else { &[] }, &mut out)?;
        let read = worth_query_ops::OpsHome::new(&w.home)
            .media_counters()
            .since(&before)
            .read_bytes;
        assert!(
            (65536..131072).contains(&read),
            "read {read} bytes on turn {at}"
        );
        assert_eq!(p.consumed, if at == 0 { finish.len() } else { 0 });
        assert_eq!(p.needs_step, at < 7);
        if p.needs_step {
            assert!(out.is_empty());
            let mut reply = Vec::new();
            r.step(other, &query, &mut reply)?;
            assert!(reply.starts_with(b"HTTP/1.1 200 "));
        }
    }
    assert!(out.starts_with(b"HTTP/1.1 204 "));
    let mut reply = Vec::new();
    r.step(id, &query, &mut reply)?;
    assert!(reply.starts_with(b"HTTP/1.1 200 "));
    data.extend_from_slice(b"end");
    assert_eq!(split(&get(&w, "", 200)?)?.1, data);
    Ok(())
}

#[test]
fn only_the_owner_can_retry_a_still_attached_upload() -> Test {
    let w = world()?;
    let token = create(&w)?;
    let query = format!("Upload-Token: {token}\r\n");
    let mut reactor = w.server.reactor()?;
    let id = reactor.connect(None)?;
    let upload = append(&token, 0, "append", &vec![5; CHUNK + 1]);
    let mut out = Vec::new();
    reactor.step(id, upload.split_at(upload.len() - 1).0, &mut out)?;
    assert!(out.is_empty());
    exchange(&w, &request("GET", "/file", "viewer", &query, b""), 404)?;
    for response in [
        get(&w, &query, 503)?,
        exchange(&w, &append(&token, 0, "finish", b"retry"), 503)?,
    ] {
        let problem: serde_json::Value = serde_json::from_slice(split(&response)?.1)?;
        assert_eq!(
            problem.get("retryable"),
            Some(&serde_json::Value::Bool(true))
        );
    }
    reactor.disconnect(id);
    assert_eq!(
        header(&get(&w, &query, 204)?, "Upload-Offset: ")?,
        CHUNK.to_string()
    );
    exchange(&w, &append(&token, CHUNK, "finish", b"retry"), 204)?;
    Ok(())
}
