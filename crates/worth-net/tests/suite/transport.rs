use super::bank::*;
use std::io::Write;
use worth_net::*;

#[test]
fn parked_mutually_authenticated_subscribers_fit_three_kib() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let ids = (0..32)
        .map(|_| s.connect())
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        s.disconnect(id)
    }
    let (_, c, first) = open(&mut s, &server, &client, None)?;
    assert!(matches!(first, WorthFrame::Reset { .. }));
    assert_eq!(
        c.negotiated_group(),
        Some(rustls::NamedGroup::X25519MLKEM768)
    );
    const N: usize = 16;
    let mut result = Ok(());
    let stats = allocation_counter::measure(|| {
        result = (0..N).try_for_each(|_| open(&mut s, &server, &client, None).map(drop));
    });
    result?;
    let heap = usize::try_from(stats.bytes_current)?.div_ceil(N);
    let slab = s.parked_bytes();
    writeln!(
        std::io::stderr(),
        "Parked bytes = {slab} slab + {heap} heap"
    )?;
    assert!(slab + heap <= 3072, "{slab} slab + {heap} heap");
    assert_eq!(w.home.census()?.live_subscriptions, 1);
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
        w.home.governance().find_principal(b"unknown")?.1,
        PrincipalStatus::Unknown
    );
    w.home.governance().deactivate_principal(w.reader)?;
    let error = open(&mut s, &server, &client, None)
        .err()
        .ok_or("suspended was accepted")?;
    assert!(matches!(
        error.downcast_ref::<Error>(),
        Some(Error::Unauthorized)
    ));
    assert_eq!(
        w.home.governance().find_principal(b"reader")?.1,
        PrincipalStatus::Suspended
    );
    assert_eq!(w.home.census()?.total(), 0);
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

#[cfg(windows)]
#[test]
fn resident_set_growth_for_established_peers() -> Test {
    fn rss() -> Test<usize> {
        use std::os::windows::process::CommandExt;
        let cmd = format!("(Get-Process -Id {}).WorkingSet64", std::process::id());
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
            .creation_flags(0x08000000)
            .output()?;
        Ok(String::from_utf8(out.stdout)?.trim().parse()?)
    }
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    for _ in 0..128 {
        open(&mut s, &server, &client, None)?;
    }
    // Measure marginal working set after warming the crypto provider,
    // allocator and shared query. Nextest gives this case its own process.
    let a = rss()?;
    for _ in 0..384 {
        open(&mut s, &server, &client, None)?;
    }
    let b = rss()?;
    let growth = b.saturating_sub(a).div_ceil(384);
    writeln!(
        std::io::stderr(),
        "working set {a} -> {b} = {growth} bytes per socket"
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
    assert_eq!(w.home.census()?.total(), 0);
    Ok(())
}
