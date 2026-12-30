//! The retry client can keep bytes, but no Rust value from the old process.

use super::super::fixture::{
    clock, config, directory, editor_home, issuer, open_on, part, principal, ApplyBatch, Cad,
    Invoice, EDITOR, HOME,
};
use worth_query_host::{
    Acted, CursorKey, Error, FsMedia, Home, HomeConfig, HomeId, PurposeId, RamDisk, RamMedia,
    RunKey,
};

#[test]
fn a_lost_reply_replays_from_bytes_in_a_fresh_process() {
    directory::reopen(
        "suite::reviewed_basis::recovery::a_lost_reply_replays_from_bytes_in_a_fresh_process",
        |path| {
            let (home, _) = Home::<Cad>::open(FsMedia::open(path).unwrap(), config()).unwrap();
            let session = home.session(principal(&home, "writer", EDITOR)).unwrap();
            let shown = session.durable_shown().unwrap();
            let payload = [29; 32];
            let key = RunKey::unbounded([17; 32]).with_request(payload);
            let mut saved = key.raw().to_vec();
            saved.extend_from_slice(&payload);
            saved.extend_from_slice(&shown.review_token().unwrap());
            session
                .act_reviewed::<ApplyBatch, _>(shown.head(), key, session.principal(), None, |d| {
                    d.insert(part("reviewed", i64::from(payload[0]), 2))
                })
                .and_then(Acted::executed)
                .unwrap();
            assert_ne!(session.branch_head().unwrap(), *shown.head().position());
            drop(shown);
            drop(session);
            home.close().unwrap();
            saved
        },
        |path, input| {
            let raw = directory::read::<32>(input);
            let payload = directory::read::<32>(input);
            let mut token = Vec::new();
            input.read_to_end(&mut token).unwrap();
            let (home, _) = Home::<Cad>::open(FsMedia::open(path).unwrap(), config()).unwrap();
            let (who, _) = home.governance().find_principal(b"writer").unwrap();
            let session = home.session(who).unwrap();
            let reviewed = session.decode_reviewed_head(&token).unwrap();
            assert_ne!(*reviewed.position(), session.branch_head().unwrap());
            let mut runs = 0;
            let mut retry = |digest| {
                let key = RunKey::unbounded(raw).with_request(digest);
                session.act_reviewed::<ApplyBatch, _>(&reviewed, key, who, None, |_| {
                    runs += 1;
                    Ok(())
                })
            };
            let result = retry(payload);
            assert!(matches!(result, Ok(Acted::Replayed { .. })), "{result:?}");
            assert!(matches!(retry([30; 32]), Ok(Acted::Conflict)));
            assert_eq!(runs, 0);
        },
    );
}

#[test]
fn only_an_intact_token_can_restore_the_shown_position() {
    let (_home, session) = editor_home();
    let shown = session.durable_shown().unwrap();
    let token = shown.review_token().unwrap();
    let decode = |bytes: &[u8]| session.decode_reviewed_head(bytes);
    assert_eq!(decode(&token).unwrap(), *shown.head());
    let plain = shown.head().position().to_wire().unwrap().to_string();
    assert!(matches!(decode(plain.as_bytes()), Err(Error::ForeignView)));
    for index in 0..token.len() {
        let mut changed = token.clone();
        changed[index] ^= 1;
        assert!(
            matches!(decode(&changed), Err(Error::ForeignView)),
            "byte {index}"
        );
        assert!(matches!(decode(&token[..index]), Err(Error::ForeignView)));
    }
    let mut overlong = token;
    overlong.push(0);
    assert!(matches!(decode(&overlong), Err(Error::ForeignView)));
}

#[test]
fn a_valid_token_is_bound_to_its_reader_purpose_and_branch() {
    let (home, session) = editor_home();
    let token = session.durable_shown().unwrap().review_token().unwrap();
    let other = home.session(principal(&home, "other", EDITOR)).unwrap();
    let purpose = home
        .session(session.principal())
        .unwrap()
        .with_purpose(Some(PurposeId::new(0)));
    let branch = home.session(session.principal()).unwrap();
    branch
        .branches()
        .switch(session.branches().create("review").unwrap())
        .unwrap();
    for foreign in [other, purpose, branch] {
        assert!(foreign.durable_shown().is_ok());
        assert!(matches!(
            foreign.decode_reviewed_head(&token),
            Err(Error::ForeignView)
        ));
    }
}

#[test]
fn neither_reusing_the_home_secret_nor_reusing_the_home_id_transfers_a_review() {
    let (_home, session) = editor_home();
    let shown = session.durable_shown().unwrap();
    let token = shown.review_token().unwrap();
    for (id, secret) in [(HomeId::from_bytes([88; 16]), [7; 32]), (HOME, [8; 32])] {
        let config = HomeConfig::new(id, clock(), CursorKey::new(secret))
            .action_issuer::<Invoice, _>(issuer());
        let other = open_on(RamMedia::new(&RamDisk::new()), config);
        let reader = other.session(principal(&other, "editor", EDITOR)).unwrap();
        assert_eq!(reader.principal(), session.principal());
        assert_eq!(
            reader.branch_head().unwrap().head(),
            shown.head().position().head()
        );
        assert!(matches!(
            reader.decode_reviewed_head(&token),
            Err(Error::ForeignView)
        ));
    }
}
