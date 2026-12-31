use super::bank::*;
use std::io::Write;
use worth_net::*;

#[test]
fn parked_mutually_authenticated_subscribers_fit_three_kib() -> Test {
    let w = World::new()?;
    use bank_program::Minimum;
    const N: usize = 16;
    let server = Keys::new()?;
    let clients = (0..N).map(|_| Keys::new()).collect::<Test<Vec<_>>>()?;
    let mut s = Server::new(
        w.home.clone(),
        server.trust(&clients)?,
        |_| Some(caller(b"reader")),
        [11; 32],
        1024,
    )?;
    s.register::<Minimum>(|p| {
        Some(Minimum {
            amount: i64::from(*p.first()?),
        })
    })?;
    let subscribe = |s: &mut Server, client: &Keys, i: u8| -> Test<_> {
        let mut c = Client::new(
            client.identity(&server)?,
            "localhost".try_into()?,
            s.verifying_key(),
        )?;
        c.subscribe(ProjectionStream::<Minimum>::new(vec![i]), None)?;
        handshake(s, c)
    };
    let ids = (0..32)
        .map(|_| s.connect())
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        s.disconnect(id)
    }
    let (_, c, first) = subscribe(&mut s, clients.first().ok_or("no client")?, 50)?;
    assert!(matches!(first, WorthFrame::Reset { .. }));
    assert_eq!(
        c.negotiated_group(),
        Some(rustls::NamedGroup::X25519MLKEM768)
    );

    let mut result: Test = Ok(());
    let stats = allocation_counter::measure(|| {
        result = (0u8..).zip(&clients).try_for_each(|(i, client)| {
            let amount = if i % 2 == 0 { i } else { i + 50 };
            let (_, _, frame) = subscribe(&mut s, client, amount)?;
            let WorthFrame::Reset {
                page: ProjectionValue::Page(rows),
                ..
            } = frame
            else {
                return Err("missing independent page".into());
            };
            assert_eq!(rows.len(), usize::from(amount <= 50));
            Ok(())
        });
    });
    result?;
    let heap = usize::try_from(stats.bytes_current)?.div_ceil(N);
    let slab = s.parked_bytes();
    writeln!(
        std::io::stderr(),
        "Parked bytes = {slab} slab + {heap} heap"
    )?;
    assert!(slab + heap <= 3072, "{slab} slab + {heap} heap");
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1
    );
    Ok(())
}

#[test]
fn only_trusted_certificates_with_active_existing_directory_records_are_admitted() -> Test {
    use worth_query_host::PrincipalStatus;
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    assert!(open(&mut s, &server, &Keys::new()?, None).is_err());
    let mut other = w.server(&server, &client, b"unknown")?;
    let error = open(&mut other, &server, &client, None)
        .err()
        .ok_or("unknown was accepted")?;
    assert!(matches!(
        error.downcast_ref::<Error>(),
        Some(Error::Unauthorized)
    ));
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .find_principal(b"unknown")?
            .1,
        PrincipalStatus::Unknown
    );
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.reader)?;
    let error = open(&mut s, &server, &client, None)
        .err()
        .ok_or("suspended was accepted")?;
    assert!(matches!(
        error.downcast_ref::<Error>(),
        Some(Error::Unauthorized)
    ));
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .find_principal(b"reader")?
            .1,
        PrincipalStatus::Suspended
    );
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn resume_requires_a_current_signed_page_bound_to_the_same_peer() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, _, first) = open(&mut s, &server, &client, None)?;
    let WorthFrame::Reset { cursor, .. } = first else {
        return Err("missing reset".into());
    };
    s.disconnect(id);
    let (_, c, current) = open(&mut s, &server, &client, Some(cursor.clone()))?;
    assert!(matches!(current, WorthFrame::UpToDate { .. }));
    assert_eq!(c.sequence(), Some(2));
    let mut changed = cursor.clone();
    changed.replace_range(..1, if cursor.starts_with('a') { "b" } else { "a" });
    assert!(matches!(
        open(&mut s, &server, &client, Some(changed))?.2,
        WorthFrame::Reset { .. }
    ));
    let another = Keys::new()?;
    let mut other = w.server(&server, &another, b"reader")?;
    assert!(matches!(
        open(&mut other, &server, &another, Some(cursor.clone()))?.2,
        WorthFrame::Reset { .. }
    ));
    w.balance(54)?;
    assert!(matches!(
        open(&mut s, &server, &client, Some(cursor))?.2,
        WorthFrame::Reset { .. }
    ));
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn resident_set_growth_for_established_peers() -> Test {
    fn rss() -> Test<usize> {
        Ok(memory_stats::memory_stats()
            .ok_or("missing process counters")?
            .physical_mem)
    }
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    // Span a full slab expansion with enough peers to amortize the
    // allocator's page commitments over a larger working set.
    const BATCH: usize = 4;
    const BATCHES: usize = 40;
    for _ in 0..96 {
        open(&mut s, &server, &client, None)?;
    }
    // Windows commits heap regions in bursts. Estimate resident growth
    // from the median of all pairwise slopes (Theil-Sen), including slab
    // growth. Neither a single region allocation nor an isolated page-out
    // should determine the result. Nextest isolates this process.
    let mut samples = Vec::with_capacity(BATCHES + 1);
    for i in 0..=BATCHES {
        samples.push(rss()?);
        if i < BATCHES {
            for _ in 0..BATCH {
                open(&mut s, &server, &client, None)?;
            }
        }
    }
    let mut slopes = Vec::new();
    for (i, &before) in samples.iter().enumerate() {
        for (j, &after) in samples.iter().enumerate().skip(i + 1) {
            slopes.push(after.saturating_sub(before).div_ceil(BATCH * (j - i)));
        }
    }
    slopes.sort_unstable();
    let growth = *slopes.get(slopes.len() / 2).ok_or("no observations")?;
    writeln!(
        std::io::stderr(),
        "resident bytes per socket = {growth}, working sets {samples:?}"
    )?;
    assert!(growth <= 3072);
    Ok(())
}

#[test]
fn fragmented_key_update_and_credit_keep_the_next_delta_readable() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    c.refresh_traffic_keys()?;
    c.credit(LIVE, 1)?;
    let mut request = Vec::new();
    c.step(&[], &mut request, now())?;
    let mut reply = Vec::new();
    for byte in request {
        s.step(id, &[byte], Some(&mut reply))?;
    }
    assert!(!reply.is_empty());
    assert!(c.step(&reply, &mut Vec::new(), now())?.is_empty());
    w.balance(91)?;
    assert!(matches!(
        read(&mut c, &mut s, id)?,
        WorthFrame::Delta { .. }
    ));
    Ok(())
}

#[test]
fn damaged_application_record_cannot_grant_credit_or_leave_a_holder() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, _) = open(&mut s, &server, &client, None)?;
    c.credit(LIVE, 1)?;
    let mut request = Vec::new();
    c.step(&[], &mut request, now())?;
    *request.last_mut().ok_or("no record")? ^= 1;
    let mut reply = Vec::new();
    assert!(matches!(
        s.step(id, &request, Some(&mut reply)),
        Err(Error::Transport)
    ));
    assert!(reply.is_empty());
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn error_display_is_human_readable_and_exposes_wrapped_sources() {
    use std::error::Error as StdError;
    let host = Error::Host(worth_query_host::Error::foreign_view());
    assert!(host.source().is_some(), "Host error must expose .source()");
    assert!(
        !host.to_string().contains("Host("),
        "Display must not emit Debug format: {host}"
    );
    let edge = Error::Edge(worth_http::Error::Busy);
    assert!(edge.source().is_some(), "Edge error must expose .source()");
    assert!(edge.to_string().contains("server is busy"));
    assert!(Error::Unauthorized.source().is_none());
    assert_eq!(
        Error::Unauthorized.to_string(),
        "peer authentication refused"
    );
}
