use super::bank::*;
use bank_program::Board;
use worth_net::*;

#[test]
fn finished_and_key_update_in_one_read_preserve_both_directions() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    for early in [false, true] {
        let mut s = w.server(&server, &client, b"reader")?;
        let mut c = Client::new(
            client.identity(&server)?,
            "localhost".try_into()?,
            s.verifying_key(),
        )?;
        let id = s.connect()?;
        let subscribe =
            |c: &mut Client| c.subscribe(ProjectionStream::<Board>::new(Vec::new()), None);
        if early {
            subscribe(&mut c)?;
        }
        let (mut req, mut resp) = (Vec::new(), Vec::new());
        c.step(&[], &mut req, now())?;
        s.step(id, &req, Some(&mut resp))?;
        req.clear();
        c.step(&resp, &mut req, now())?;
        c.refresh_traffic_keys()?;
        if !early {
            subscribe(&mut c)?;
        }
        c.step(&[], &mut req, now())?;
        resp.clear();
        assert_eq!(s.step(id, &req, Some(&mut resp))?.consumed, req.len());
        assert!(matches!(
            c.step(&resp, &mut Vec::new(), now())?.as_slice(),
            [WorthFrame::Reset { .. }]
        ));
        c.credit(LIVE, 1)?;
        send(&mut c, &mut s, id)?;
        w.balance(if early { 52 } else { 51 })?;
        assert!(matches!(
            read(&mut c, &mut s, id)?,
            WorthFrame::Delta { .. }
        ));
    }
    Ok(())
}

#[test]
fn fragmented_first_record_then_three_pipelined_blobs() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    c.credit(2, 3)?;
    send(&mut c, &mut s, id)?;
    let mut encrypted = Vec::new();
    for i in 1..=3 {
        s.blob_chunk(id, 2, &[i; 11259])?;
        s.step(id, &[], Some(&mut encrypted))?;
    }
    let (first, rest) = encrypted.split_at_checked(2048).ok_or("missing pipeline")?;
    assert!(c.step(first, &mut Vec::new(), now())?.is_empty());
    let frames = c.step(rest, &mut Vec::new(), now())?;
    assert_eq!(frames.len(), 3);
    for (i, f) in (1..=3).zip(frames) {
        assert!(
            matches!(f,WorthFrame::BlobChunk(data) if data.get(4..)==Some([i;11259].as_slice()))
        );
    }
    Ok(())
}

#[test]
fn oversized_values_are_refused_before_copying_the_payload() {
    let large = vec![7; 1024 * 1024];
    for frame in [
        WorthFrame::Subscribe {
            path: "board".into(),
            params: ProjectionValue::Params(large.clone().into()),
        },
        WorthFrame::BlobChunk(large.into()),
    ] {
        let stats = allocation_counter::measure(|| {
            assert!(matches!(
                WorthBin::encode(&frame),
                Err(worth_http::Error::TooLarge)
            ));
        });
        assert!(stats.bytes_max < 16384);
    }
}

fn limit_page(n: usize, cursor: usize) -> WorthFrame {
    WorthFrame::Reset {
        page: ProjectionValue::Page(vec![ProjectedRow {
            id: 1u128.to_be_bytes(),
            fields: vec![(0, Scalar::Text("s".repeat(n)))],
        }]),
        cursor: "0".repeat(cursor),
    }
}

#[test]
fn cursor_space_and_oversized_delta_use_exact_signed_frame_limit() -> Test {
    use bank_program::{Print, Statement, Statements};
    use worth_query_host::Run;
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    s.register::<Statements>(|_| Some(Statements))?;
    let session = w.home.session(w.author)?;
    let size = MAX_FRAME_BYTES - 2 - WorthBin::encode(&limit_page(1000, 224))?.len() + 1000;
    assert!(WorthBin::encode(&limit_page(size + 1, 0)).is_ok());
    assert!(WorthBin::encode(&limit_page(size + 1, 224)).is_err());
    let replace = |previous: Option<bank_program::EntityRef<Statement>>, len| -> Test<_> {
        let text = "s".repeat(len);
        let detail = bank_program::Label::new(&text)?;
        Ok(session
            .act(Run::fresh(w.author, Print {}), |draft, _| {
                draft.in_scope(SCOPE);
                if let Some(row) = previous {
                    draft.delete(row)?;
                }
                draft.insert(Statement {
                    detail: detail.clone(),
                })
            })?
            .executed()?
            .0)
    };
    let row = replace(None, size)?;
    let mut c = Client::new(
        client.identity(&server)?,
        "localhost".try_into()?,
        s.verifying_key(),
    )?;
    c.subscribe(ProjectionStream::<Statements>::new(Vec::new()), None)?;
    let (id, mut c, first) = handshake(&mut s, c)?;
    assert_eq!(WorthBin::encode(&first)?.len() + 2, MAX_FRAME_BYTES);
    c.credit(LIVE, 2)?;
    send(&mut c, &mut s, id)?;
    // A Leave followed by an Enter exceeds the limit. A Reset fits exactly.
    let row = replace(Some(row), size)?;
    let frame = read(&mut c, &mut s, id)?;
    assert!(matches!(frame, WorthFrame::Reset { .. }));
    assert_eq!(WorthBin::encode(&frame)?.len() + 2, MAX_FRAME_BYTES);
    replace(Some(row), size + 1)?;
    assert_eq!(read(&mut c, &mut s, id)?, WorthFrame::PageTooLarge);
    assert_eq!(c.lease_deadline(), None);
    Ok(())
}

#[test]
fn after_would_block_delta_preempts_every_unstarted_chunk() -> Test {
    struct Blocked;
    impl std::io::Write for Blocked {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::WouldBlock.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    c.credit(2, 5)?;
    c.credit(LIVE, 1)?;
    send(&mut c, &mut s, id)?;
    for i in 0..5 {
        s.blob_chunk(id, 2, &[i; MAX_FRAME_BYTES - 8])?;
    }
    assert!(s.step(id, &[], Some(&mut Blocked))?.wants_write);
    w.balance(123)?;
    let mut response = Vec::new();
    let progress = s.step(id, &[], Some(&mut response))?;
    assert_eq!(progress.queued_frames, 4);
    assert!(matches!(
        c.step(&response, &mut Vec::new(), now())?.as_slice(),
        [WorthFrame::BlobChunk(_), WorthFrame::Delta { .. }]
    ));
    Ok(())
}

#[test]
fn coalesced_keepalives_yield_to_other_peers_and_shutdown() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut d = WorthNetDaemon::new(w.server(&server, &client, b"reader")?)?;
    let (id, mut c, _) = open(d.server(), &server, &client, None)?;
    let (other, mut revoked, _) = open(d.server(), &server, &client, None)?;
    let mut requests = Vec::new();
    for _ in 0..32 {
        c.renew()?;
        c.step(&[], &mut requests, now())?;
    }
    let progress = d.server().step(id, &requests, None)?;
    assert_eq!(progress.queued_frames, 2);
    assert!(matches!(
        read(&mut c, d.server(), id)?,
        WorthFrame::UpToDate { .. }
    ));
    assert_eq!(c.sequence(), Some(2));
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.reader)?;
    assert_eq!(read(&mut revoked, d.server(), other)?, WorthFrame::Revoked);
    d.shutdown().request()?;
    assert!(!d.pump()?);
    assert_eq!(read(&mut c, d.server(), id)?, WorthFrame::Revoked);
    assert!(d.pump()?);
    Ok(())
}
