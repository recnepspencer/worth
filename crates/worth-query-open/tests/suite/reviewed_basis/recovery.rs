//! The retry client can keep bytes, but no Rust value from the old process.

use super::super::fixture::{
    cad_with_hooks, clock, config, directory, editor_home, issuer, open_on, principal, text,
    ApplyBatch, Cad, CadHooks, Invoice, EDITOR, HOME,
};
use crate::suite::fixture::cad;
use worth_query_decl::PurposeId;
use worth_query_host::{HomeId, IdempotencyKey};
use worth_query_open::{CursorKey, FsMedia, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::OpsSessionExt;

#[test]
fn a_lost_reply_replays_from_bytes_in_a_fresh_process() {
    directory::reopen(
        "suite::reviewed_basis::recovery::a_lost_reply_replays_from_bytes_in_a_fresh_process",
        |path| {
            let (home, _) = cad(worth_query_open::HomeBuilder::<Cad>::new(
                FsMedia::open(path).unwrap(),
                config(),
            ))
            .open()
            .unwrap();
            let session = home.session(principal(&home, "writer", EDITOR)).unwrap();
            let shown = session.durable_shown().unwrap();
            let payload = [29; 32];
            let raw = [17u8; 32];
            let key = IdempotencyKey::unbounded(raw);
            let mut saved = raw.to_vec();
            saved.extend_from_slice(&payload);
            saved.extend_from_slice(&shown.review_token().unwrap());
            session
                .execute(
                    &session
                        .plan_reviewed(
                            shown.head(),
                            key,
                            ApplyBatch {
                                insert_name: Some(text("reviewed")),
                                insert_x: Some(i64::from(payload[0])),
                                ..ApplyBatch::empty()
                            },
                        )
                        .unwrap(),
                    None,
                )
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
            let hooks = CadHooks::default();
            let (home, _) = cad_with_hooks(
                worth_query_open::HomeBuilder::<Cad>::new(FsMedia::open(path).unwrap(), config()),
                hooks.clone(),
            )
            .open()
            .unwrap();
            let (who, _) = worth_query_ops::OpsHome::new(&home)
                .governance()
                .find_principal(b"writer")
                .unwrap();
            let session = home.session(who).unwrap();
            let reviewed = session.decode_reviewed_head(&token).unwrap();
            assert_ne!(*reviewed.position(), session.branch_head().unwrap());
            let retry = |digest: [u8; 32]| {
                let key = IdempotencyKey::unbounded(raw);
                session.execute(
                    &session
                        .plan_reviewed(
                            &reviewed,
                            key,
                            ApplyBatch {
                                insert_name: Some(text("reviewed")),
                                insert_x: Some(i64::from(digest[0])),
                                ..ApplyBatch::empty()
                            },
                        )
                        .unwrap(),
                    None,
                )
            };
            let result = retry(payload);
            assert!(result.is_ok(), "{result:?}");
            assert!(matches!(
                retry([30; 32]).map_err(worth_query_host::Refused::from),
                Err(worth_query_host::Refused::IdempotencyConflict {})
            ));
            assert_eq!(
                hooks
                    .apply_batch_calls
                    .load(std::sync::atomic::Ordering::SeqCst),
                0
            );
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
    assert!(matches!(decode(plain.as_bytes()), Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
    for index in 0..token.len() {
        let mut changed = token.clone();
        changed[index] ^= 1;
        assert!(
            matches!(decode(&changed), Err(ref e) if e.code() == "REL_FOREIGN_VIEW"),
            "byte {index}"
        );
        assert!(matches!(decode(&token[..index]), Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
    }
    let mut overlong = token;
    overlong.push(0);
    assert!(matches!(decode(&overlong), Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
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
            Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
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
            Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
    }
}

#[test]
fn a_reviewed_publication_survives_checkpoint_inspection_and_isolated_restore() {
    use super::super::{
        directory_open::in_directory,
        fixture::{entrant, VIEWER},
    };
    use worth_query_decl::lowering::Disclosed;
    use worth_query_open::{DirectoryMode, RecoveryLimits};
    use worth_query_ops::{BackupArchive, BackupRequest};
    in_directory("reviewed-publication", |path| {
        let (home, editor) = editor_home();
        let viewer = principal(&home, "viewer", VIEWER);
        let supplier = entrant(&home, "supplier");
        let shown = editor.durable_shown().unwrap();
        let token = shown.review_token().unwrap();
        let key = IdempotencyKey::unbounded([31; 32]);
        let row = editor
            .execute(
                &editor
                    .plan_reviewed(
                        shown.head(),
                        key,
                        ApplyBatch {
                            insert_name: Some(text("reviewed")),
                            insert_x: Some(17),
                            ..ApplyBatch::empty()
                        },
                    )
                    .unwrap(),
                None,
            )
            .unwrap();
        let row = row.unwrap();
        let head = editor.pin().unwrap().commit();
        let request = BackupRequest {
            attempt: [3; 32],
            deployment: [4; 32],
            limits: RecoveryLimits::default(),
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        assert_eq!(receipt.cut.main, head);
        let review = editor.decode_reviewed_head(&token).unwrap();
        assert!(editor
            .execute(
                &editor
                    .plan_reviewed(
                        &review,
                        key,
                        ApplyBatch {
                            insert_name: Some(text("reviewed")),
                            insert_x: Some(17),
                            ..ApplyBatch::empty()
                        },
                    )
                    .unwrap(),
                None
            )
            .is_ok());
        drop((shown, editor, archive));
        home.close().unwrap();
        let archive = BackupArchive::open(path).unwrap();
        let base = archive.verify(receipt.id, request.limits).unwrap();
        let release = cad(worth_query_open::HomeBuilder::<Cad>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        ))
        .installed_release(request.deployment)
        .unwrap();
        assert_eq!(
            base.inspect(&release, request.limits).unwrap().cut,
            receipt.cut
        );
        let child = path.with_extension("child");
        let later = clock();
        later.advance(std::time::Duration::from_secs(30)).unwrap();
        let builder = |mode| {
            cad(worth_query_open::HomeBuilder::<Cad>::directory(
                &child,
                mode,
                HomeConfig::new(
                    HomeId::from_bytes([55; 16]),
                    later.clone(),
                    CursorKey::new([9; 32]),
                )
                .action_issuer::<Invoice, _>(issuer()),
            ))
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                request.deployment,
            ))
        };
        let (restored, report) = builder(DirectoryMode::CreateOnly)
            .restore_isolated(base)
            .unwrap();
        assert_eq!(report.prefix.main_head, head);
        restored.close().unwrap();
        let reopened = builder(DirectoryMode::ExistingOnly)
            .open_isolated()
            .unwrap();
        let pin = reopened.inspect(viewer).unwrap();
        assert_eq!(pin.commit(), head);
        let visible = pin.view(row).unwrap();
        assert_eq!((visible.x, visible.cost), (17, Disclosed::Withheld));
        assert!(!reopened.inspect(supplier).unwrap().exists(row).unwrap());
        drop(pin);
        reopened.close().unwrap();
    });
}
