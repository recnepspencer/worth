use super::*;
use worth_query_decl::lowering::{encode_column, Seal};
use worth_query_host::{reveal_intent, KeyVersion};

const CANARY: &str = "never-in-a-page-PIN-7302";
fn secret(w: &World, who: &str, op: &str, bytes: &[u8], status: u16) -> Test<Vec<u8>> {
    exchange(
        w,
        &request(
            "POST",
            "/pin",
            who,
            &format!("Secret-Operation: {op}\r\n"),
            bytes,
        ),
        status,
    )
}

#[test]
fn only_a_fresh_reveal_returns_plaintext_even_after_rotation() -> Test {
    let w = world()?;
    let read = |who| exchange(&w, &request("GET", "/list", who, "", b""), 200);
    let before = read("viewer")?;
    let denied = secret(&w, "viewer", "reveal", b"first", 401)?;
    // The refusal names the step-up to sign, the same for every caller.
    let challenge = StepUpChallenge::new(
        reveal_intent(w.vault, Vault::PIN),
        [GrantTarget::Entity(w.vault.id())],
    );
    assert_eq!(
        header(&denied, "WWW-Authenticate: ")?,
        challenge.header_value()
    );
    assert_eq!(secret(&w, "owner", "reveal", b"", 401)?, denied);
    let rotate_denied = secret(&w, "viewer", "rotate", b"", 404)?;
    let bytes = encode_column(&Pin::new(CANARY)?)?.into_vec();
    let seal = secret(&w, "owner", "seal", &bytes, 204)?;
    assert_eq!(read("viewer")?, before);
    assert_eq!(
        w.home.session(w.viewer)?.pin()?.view(w.vault)?.pin.seal(),
        &Seal::Withheld
    );
    assert_eq!(secret(&w, "viewer", "reveal", b"first", 401)?, denied);
    assert_eq!(secret(&w, "viewer", "rotate", b"", 404)?, rotate_denied);
    assert_eq!(secret(&w, "owner", "reveal", b"invalid", 401)?, denied);
    let revealed = secret(&w, "owner", "reveal", b"first", 200)?;
    assert_eq!(split(&revealed)?.1, bytes);
    assert_eq!(header(&revealed, "Cache-Control: ")?, "private, no-store");
    assert!(header(&revealed, "ETag: ").is_err());
    assert_eq!(secret(&w, "owner", "reveal", b"first", 401)?, denied);
    w.keys.activate_version(KeyVersion::new(2), [5; 32])?;
    let rotated = secret(&w, "owner", "rotate", b"", 204)?;
    let row = w.home.session(w.owner)?.pin()?.view(w.vault)?;
    assert_eq!(
        row.pin.envelope().ok_or("sealed")?.summary().key_version(),
        KeyVersion::new(2)
    );
    assert_eq!(secret(&w, "owner", "reveal", b"first", 401)?, denied);
    assert_eq!(
        split(&secret(&w, "owner", "reveal", b"second", 200)?)?.1,
        bytes
    );
    for output in [before, read("owner")?, seal, rotated, denied, rotate_denied] {
        assert!(!output.windows(CANARY.len()).any(|b| b == CANARY.as_bytes()));
    }
    Ok(())
}

/// Twin worlds that differ only in whether the row still exists: a caller
/// who may not reveal it gets the same challenge, byte for byte, with or
/// without a fresh credential.
#[test]
fn a_reveal_refuses_a_deleted_row_as_it_refuses_a_withheld_one() -> Test {
    let (kept, gone) = (world()?, world()?);
    (gone.home.session(gone.owner)?).act(DeleteVault { vault: gone.vault })?;
    for body in [&b""[..], b"first", b"invalid"] {
        assert_eq!(
            secret(&gone, "viewer", "reveal", body, 401)?,
            secret(&kept, "viewer", "reveal", body, 401)?
        );
    }
    Ok(())
}

#[test]
fn a_reusable_policy_never_releases_plaintext() -> Test {
    let w = open(&RamDisk::new(), 1, false)?;
    secret(
        &w,
        "owner",
        "seal",
        encode_column(&Pin::new(CANARY)?)?.as_bytes(),
        204,
    )?;
    secret(&w, "owner", "reveal", b"first", 401)?;
    Ok(())
}

#[test]
fn a_stalled_reveal_spends_once_and_drops_its_reply_on_suspension() -> Test {
    use super::super::bank::Stalled;
    let w = world()?;
    secret(
        &w,
        "owner",
        "seal",
        encode_column(&Pin::new(CANARY)?)?.as_bytes(),
        204,
    )?;
    let mut reactor = w.server.reactor()?;
    let id = reactor.connect(None)?;
    let input = request(
        "POST",
        "/pin",
        "owner",
        "Secret-Operation: reveal\r\n",
        b"first",
    );
    let progress = reactor.step(id, &input, &mut Stalled)?;
    assert!(progress.wants_write);
    exchange(&w, &input, 401)?;
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.owner)?;
    let mut bytes = Vec::new();
    assert!(reactor.step(id, &[], &mut bytes)?.closed);
    assert!(bytes.is_empty());
    Ok(())
}

#[test]
fn a_secret_write_losing_the_wal_reply_reports_only_the_disposition() -> Test {
    let disk = RamDisk::new();
    let (media, arm) = crate::suite::wal_reply::on(&disk);
    let w = open_on(media, 1, true)?;
    let bytes = encode_column(&Pin::new(CANARY)?)?.into_vec();
    arm(1);
    let reply = secret(&w, "owner", "seal", &bytes, 503)?;
    crate::suite::wal_reply::check(&reply)?;
    assert!(!std::str::from_utf8(&reply)?.contains(CANARY));
    Ok(())
}
