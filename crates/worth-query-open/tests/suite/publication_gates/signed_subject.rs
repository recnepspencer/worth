use super::*;
use worth_query_ops::OpsRefTransactionExt;
use worth_query_ops::OpsSessionExt;
use worth_query_ops::{SignedMergePreparation, SignedMergeStatus};

#[test]
fn only_the_admitted_subject_can_mark_the_item() {
    for diverged in [false, true] {
        let w = world(diverged);
        let reviewer = reviewer(&w);
        for valid in [false, true] {
            let refs = w
                .refs()
                .pin(PIN, LandedCommit)
                .tag(SLOT, None, LandedCommit)
                .protect(w.source, frozen());
            let shown = refs.review(w.source).unwrap();
            let approved_item = if valid { w.item } else { w.other };
            let p = refs
                .plan_signed_merge(
                    &shown,
                    [6; 32],
                    Authorize {
                        approved_item,
                        item: w.item,
                        amount: 6,
                        package: None,
                    },
                )
                .unwrap();
            reviewer.branches().approve(p.proposal()).unwrap();
            let result = w.session.prepare_signed_merge(&p, None, |_| Ok(()));
            if !valid {
                assert!(result.is_err());
                w.assert_untouched();
                continue;
            }
            let SignedMergePreparation::Staged(stage, ()) = result.unwrap() else {
                panic!("missing stage")
            };
            let SignedMergeStatus::Published(receipt) =
                w.session.publish_signed_merge(stage).unwrap()
            else {
                panic!("missing receipt")
            };
            assert_eq!(receipt.digest, p.digest());
            assert_eq!(
                w.session
                    .commit_info(receipt.commit)
                    .unwrap()
                    .unwrap()
                    .parents()
                    .len(),
                2
            );
        }
    }
}

fn reviewer(w: &World) -> Session<Ship> {
    let reviewer = w
        ._home
        .session(principal(
            &w._home,
            "review",
            &[OWNER, &[Ability::Approve]].concat(),
        ))
        .unwrap();
    super::super::fixture::grant(
        &w._home,
        ("source reviewer", reviewer.principal()),
        OWNER,
        worth_query_host::GrantTarget::Branch(w.source),
    );
    reviewer
}

#[test]
fn custody_survives_cancellation_and_directory_recovery() {
    use std::io::Read;
    use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};
    super::super::directory_open::in_directory("signed-attachment", |path| {
        let open = |mode| {
            worth_query_open::HomeBuilder::<Ship>::directory(path, mode, config())
                .open()
                .unwrap()
                .0
        };
        let w = world_on(open(CreateOnly), true);
        let reviewer = reviewer(&w);
        let actor = w.session.principal();
        let item = w.item;
        let contents = vec![19; 70_000];
        let mut upload = w.session.upload_blob().unwrap();
        upload.push(&contents).unwrap();
        let uploaded = upload.commit().unwrap();
        let refs = w
            .refs()
            .pin(PIN, LandedCommit)
            .tag(SLOT, None, LandedCommit)
            .protect(w.source, frozen());
        let shown = refs.review(w.source).unwrap();
        let ticket = [77; 32];
        let package = worth_query_decl::InlineBytes::new(
            worth_value::encode_column(&uploaded).unwrap().into_vec(),
        )
        .unwrap();
        let plan = refs
            .plan_signed_merge(
                &shown,
                ticket,
                Authorize {
                    approved_item: item,
                    item,
                    amount: 6,
                    package: Some(package),
                },
            )
            .unwrap();
        let stage = || w.session.prepare_signed_merge(&plan, None, |_| Ok(()));
        assert!(stage().is_err());
        reviewer.branches().approve(plan.proposal()).unwrap();
        drop(stage().unwrap());
        w.assert_untouched();
        assert!(w.session.open_blob(item, Item::PACKAGE).unwrap().is_none());
        let SignedMergePreparation::Staged(prepared, ()) = stage().unwrap() else {
            panic!("missing stage")
        };
        let digest = plan.digest();
        let result = w.session.publish_signed_merge(prepared).unwrap();
        assert!(matches!(result, SignedMergeStatus::Published(_)));
        drop((reviewer, w, plan, shown));
        let home = open(ExistingOnly);
        let session = home.session(actor).unwrap();
        let SignedMergeStatus::Published(receipt) =
            session.signed_merge_status(ticket, digest).unwrap()
        else {
            panic!("missing receipt")
        };
        assert_eq!(receipt.commit, session.pin().unwrap().commit());
        let mut restored = Vec::new();
        session
            .open_blob(item, Item::PACKAGE)
            .unwrap()
            .unwrap()
            .read_to_end(&mut restored)
            .unwrap();
        assert_eq!(restored, contents);
    });
}

#[test]
fn the_publication_clock_rechecks_the_signed_witness() {
    let clock = super::super::fixture::clock();
    let config = super::super::fixture::config_at(clock.clone());
    let home = worth_query_open::HomeBuilder::<Ship>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap()
        .0;
    let w = world_on(home, false);
    let reviewer = reviewer(&w);
    let refs = w
        .refs()
        .pin(PIN, LandedCommit)
        .tag(SLOT, None, LandedCommit)
        .protect(w.source, frozen());
    let shown = refs.review(w.source).unwrap();
    let p = refs
        .plan_signed_merge(
            &shown,
            [1; 32],
            Authorize {
                approved_item: w.item,
                item: w.item,
                amount: 6,
                package: None,
            },
        )
        .unwrap();
    reviewer.branches().approve(p.proposal()).unwrap();
    let SignedMergePreparation::Staged(stage, ()) = w
        .session
        .prepare_signed_merge(&p, None, |_| Ok(()))
        .unwrap()
    else {
        panic!("missing stage")
    };
    clock.advance(std::time::Duration::from_micros(10)).unwrap();
    assert!(w.session.publish_signed_merge(stage).is_err());
    w.assert_untouched();
    assert!(matches!(
        w.session.signed_merge_status(p.ticket(), p.digest()),
        Ok(SignedMergeStatus::Unused)
    ));
}
