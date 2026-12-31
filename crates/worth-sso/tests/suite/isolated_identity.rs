use super::{
    enterprise_world::{Enterprise, OKTA},
    fixture::*,
    oidc_client::*,
    passkey_device::ORIGIN,
    restore::{directory_home, in_directory},
    sso_world::{notes, Front, Redirect, CALLBACK, CLIENT},
};
use aws_lc_rs::digest::{digest, SHA256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use worth_query_open::{CursorKey, DirectoryMode, HomeConfig, ManualClock};
use worth_sso::*;

fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]))
}

fn reader(path: &Path, clock: &Arc<ManualClock>) -> Test<IsolatedIdentityHome> {
    let snapshot = worth_query_open::HomeBuilder::directory(
        path,
        worth_query_open::DirectoryMode::ExistingOnly,
        config(clock),
    )
    .open_read_only()?;
    Ok(IsolatedIdentityHome::new(snapshot))
}

fn custody() -> Test<KeyCustody> {
    Ok(Arc::new(Custody::new()?).key_custody())
}

fn files(root: &Path) -> Test<BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)>> {
    let mut result = BTreeMap::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::metadata(&path)?;
        let hash = if meta.is_dir() {
            result.extend(files(&path)?);
            vec![]
        } else if meta.len() == 0 {
            // Windows denies even an EOF read of the writer's locked file.
            // Length already determines its entire contents.
            digest(&SHA256, &[]).as_ref().to_vec()
        } else {
            // Windows refuses even an EOF read of the locked writer file.
            // Its zero length determines the bytes to hash.
            let bytes = if meta.len() == 0 {
                Vec::new()
            } else {
                fs::read(&path)?
            };
            digest(&SHA256, &bytes).as_ref().to_vec()
        };
        result.insert(path, (meta.len(), meta.modified()?, hash));
    }
    Ok(result)
}

fn denied(view: &IsolatedIdentityHome, pair: &IssuedSession) -> Test {
    assert_refused!(
        view.authenticate_refresh(&pair.refresh, AUDIENCE),
        Error::CredentialRefused
    );
    assert_refused!(
        view.verify_bearer(&pair.access, AUDIENCE, &custody()?),
        Error::CredentialRefused
    );
    Ok(())
}

#[test]
fn inspecting_credentials_leaves_every_file_and_the_current_grant_untouched() -> Test {
    in_directory("inspect-credentials", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let writer = IdentityHome::open(home.clone(), custody()?)?;
        let who = subject(1);
        writer.register_subject(who)?;
        let first = writer.issue_session(auth(who))?;
        let locked = worth_query_open::HomeBuilder::<Identity>::directory(
            path,
            DirectoryMode::ExistingOnly,
            config(&clock),
        )
        .provide(custody()?)
        .open()
        .err()
        .ok_or("second writer")?;
        assert_eq!(locked.spec().code, "STORE_WRITER_LOCKED");
        let before = files(path)?;
        assert!(!before.is_empty());
        let view = reader(path, &clock)?;
        let keys = custody()?;
        assert_eq!(
            view.verify_bearer(&first.access, AUDIENCE, &keys)?,
            claims(who, &first)
        );
        let expected = TokenClaims {
            expires_at: first.refresh_expires_at,
            ..claims(who, &first)
        };
        assert_eq!(
            view.authenticate_refresh(&first.refresh, AUDIENCE)?,
            expected
        );
        assert_refused!(
            view.authenticate_refresh(&first.refresh, "other"),
            Error::CredentialRefused
        );
        assert_refused!(
            view.verify_bearer(&first.access, "other", &keys),
            Error::CredentialRefused
        );
        let unknown = RefreshTokenSecret::from_wire(&"A".repeat(43))?;
        assert_refused!(
            view.authenticate_refresh(&unknown, AUDIENCE),
            Error::CredentialRefused
        );
        let mut parts = Parts::of(&first.access)?;
        parts.signature = flip(&parts.signature, 0)?;
        assert_refused!(
            view.verify_bearer(&parts.token(), AUDIENCE, &keys),
            Error::CredentialRefused
        );
        drop(view);
        assert_eq!(files(path)?, before);
        let second = writer.rotate_refresh(&first.refresh, AUDIENCE)?;
        let before = files(path)?;
        let view = reader(path, &clock)?;
        assert_refused!(
            view.authenticate_refresh(&first.refresh, AUDIENCE),
            Error::CredentialRefused
        );
        assert_eq!(
            view.authenticate_refresh(&second.refresh, AUDIENCE)?,
            expected
        );
        assert_eq!(files(path)?, before);
        writer.logout(second.family_id)?;
        denied(&reader(path, &clock)?, &second)?;
        worth_query_ops::OpsHome::new(&home).checkpoint()?;
        denied(&reader(path, &clock)?, &second)
    })
}

#[test]
fn retirement_standing_and_expiry_are_checked_independently() -> Test {
    in_directory("credential-standing", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let writer = IdentityHome::open(home.clone(), custody()?)?;
        let who = subject(2);
        let principal = writer.register_subject(who)?;
        let pair = writer.issue_session(auth(who))?;
        let old = writer.rotate_signing_key()?;
        reader(path, &clock)?.verify_bearer(&pair.access, AUDIENCE, &custody()?)?;
        writer.retire_signing_key(old)?;
        let view = reader(path, &clock)?;
        assert_refused!(
            view.verify_bearer(&pair.access, AUDIENCE, &custody()?),
            Error::CredentialRefused
        );
        view.authenticate_refresh(&pair.refresh, AUDIENCE)?;
        let pair = writer.rotate_refresh(&pair.refresh, AUDIENCE)?;
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .deactivate_principal(principal)?;
        denied(&reader(path, &clock)?, &pair)?;
        writer.register_subject(who)?;
        writer.logout_everywhere(who)?;
        denied(&reader(path, &clock)?, &pair)?;
        let pair = writer.issue_session(auth(who))?;
        let view = reader(path, &clock)?;
        assert_eq!(
            view.verify_bearer(&pair.access, AUDIENCE, &custody()?)?
                .sign_outs,
            1
        );
        clock.advance(TTL)?;
        assert_refused!(
            view.verify_bearer(&pair.access, AUDIENCE, &custody()?),
            Error::CredentialRefused
        );
        view.authenticate_refresh(&pair.refresh, AUDIENCE)?;
        clock.advance(REFRESH_TTL - TTL)?;
        denied(&view, &pair)
    })
}

#[test]
fn federated_code_exchange_keeps_its_provider_principal_on_read_only_resume() -> Test {
    in_directory("federated-reader", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let w = Enterprise::with_identity(
            home,
            clock.clone(),
            SsoConfig::new(ORIGIN)?.client(notes()),
        )?;
        let (cookie, _) = w.signed_in(&w.federate(OKTA, "alice", |_| {})?)?;
        let pkce = pkce(7);
        let tx = tx_of(&w.get(&authorization(&pkce, &[]), None)?)?;
        let redirect = complete(&w, &cookie, &tx)?.decode::<Redirect>()?;
        let code = code_of(redirect.location.as_str())?;
        let tokens = redeem(&w, &code, CALLBACK, &pkce.verifier)?;
        let body = tokens.text()?;
        let refresh =
            RefreshTokenSecret::from_wire(member(body, "refresh_token").ok_or("refresh")?)?;
        let access = member(body, "access_token").ok_or("access")?;
        let before = files(path)?;
        let view = reader(path, &clock)?;
        let claims = view.authenticate_refresh(&refresh, CLIENT)?;
        assert_eq!(&*claims.principal_key, b"idp:okta:sub:alice");
        let bearer = view.verify_bearer(access, CLIENT, &custody()?)?;
        assert_eq!(
            bearer,
            TokenClaims {
                expires_at: bearer.expires_at,
                ..claims
            }
        );
        drop(view);
        assert_eq!(files(path)?, before);
        w.sso.identity().rotate_refresh(&refresh, CLIENT)?;
        Ok(())
    })
}

#[test]
fn a_reader_can_authenticate_while_the_writer_rotates_revokes_and_checkpoints() -> Test {
    in_directory("concurrent-credentials", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let writer = IdentityHome::open(home.clone(), custody()?)?;
        let who = subject(3);
        writer.register_subject(who)?;
        let stable = writer.issue_session(auth(who))?;
        let changing = writer.issue_session(auth(who))?;
        let view = reader(path, &clock)?;
        let keys = custody()?;
        std::thread::scope(|scope| -> Test {
            let write = scope.spawn(|| -> Result<(), Error> {
                let next = writer.rotate_refresh(&changing.refresh, AUDIENCE)?;
                writer.logout(next.family_id)?;
                worth_query_ops::OpsHome::new(&home).checkpoint()?;
                Ok(())
            });
            for _ in 0..4 {
                view.authenticate_refresh(&stable.refresh, AUDIENCE)?;
                assert_eq!(
                    view.verify_bearer(&stable.access, AUDIENCE, &keys)?,
                    claims(who, &stable)
                );
            }
            write.join().map_err(|_| "writer panicked")??;
            Ok(())
        })?;
        let fresh = reader(path, &clock)?;
        denied(&fresh, &changing)?;
        fresh.authenticate_refresh(&stable.refresh, AUDIENCE)?;
        fresh.verify_bearer(&stable.access, AUDIENCE, &keys)?;
        Ok(())
    })
}

#[test]
fn later_spends_override_rewound_refresh_generation_and_active_key() -> Test {
    in_directory("later-spends", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let writer = IdentityHome::open(home.clone(), custody()?)?;
        writer.register_subject(subject(4))?;
        let pair = writer.issue_session(auth(subject(4)))?;
        let archive = super::restore::Archiving::begin(&home, path)?;
        writer.rotate_refresh(&pair.refresh, AUDIENCE)?;
        let retired = writer.rotate_signing_key()?;
        writer.retire_signing_key(retired)?;
        let archive = archive.end(&home)?;
        drop((writer, home));
        use worth_query_open::LaterAuthority;
        use worth_query_open::OpenErrorExt;
        let Err(refused) = archive.restore("refuse", &clock, LaterAuthority::Refuse) else {
            return Err("expected later spends".into());
        };
        let later = *refused.revoked_later().ok_or("expected later spends")?;
        let original = IsolatedIdentityHome::new(archive.restore(
            "original",
            &clock,
            LaterAuthority::Acknowledge(Box::new(later)),
        )?);
        original.authenticate_refresh(&pair.refresh, AUDIENCE)?;
        original.verify_bearer(&pair.access, AUDIENCE, &custody()?)?;
        let snapshot = archive.restore("applied", &clock, LaterAuthority::Apply)?;
        let view = IsolatedIdentityHome::new(snapshot);
        denied(&view, &pair)
    })
}
