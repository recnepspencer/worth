//! Both real Source completion modes refuse READ independently of Public Parent.
use super::*;
#[test]
fn native_source_read_requires_permission_at_the_pin_and_head() {
    lifecycle::run(|| {
        let setup = Setup::new();
        let request = setup
            .world
            .runtime()
            .request(&setup.principal, &setup.scope)
            .on_branch(setup.world.current_world());
        let source = || ReadSource {
            directory: "catalog".into(),
        };
        let original = request.query(native()).execute().unwrap();
        assert_eq!(
            original
                .rows()
                .iter()
                .map(|row| row.identity.as_str())
                .collect::<Vec<_>>(),
            ["authorized-item"]
        );
        let basis = request.retain_current_read().unwrap();
        assert_eq!(
            request.at(&basis).query(source()).execute().unwrap().rows(),
            original.rows(),
        );
        assert_eq!(
            request.at(&basis).query(native()).execute().unwrap().rows(),
            original.rows(),
        );
        setup.insert_item("head-item", "shaded", 0x919c_0012);
        let head = request.query(native()).execute().unwrap();
        assert_eq!(
            head.rows()
                .iter()
                .map(|row| row.identity.as_str())
                .collect::<Vec<_>>(),
            ["authorized-item", "head-item"]
        );
        assert_eq!(
            request.at(&basis).query(native()).execute().unwrap().rows(),
            original.rows(),
        );
        let before = callbacks(&setup.calls.native);
        setup.set_readable(false, 0x919c_0010);
        for result in [
            request.query(native()).execute(),
            request.at(&basis).query(native()).execute(),
        ] {
            assert_managed_source_denied(result.err().expect("Source READ was revoked"));
        }
        for result in [
            request.query(source()).execute(),
            request.at(&basis).query(source()).execute(),
        ] {
            let denial = result.err().expect("direct Source READ was revoked");
            assert!(
                matches!(denial, WorthQueryApplicationRequestQueryDenial::Admission(ref cause)
                    if denied_read(cause)),
                "{denial:?}"
            );
        }
        assert_eq!(callbacks(&setup.calls.native), before);
        assert_eq!(original.rows()[0].name, "shared");
        let withheld = request.retain_current_read().unwrap();
        setup.set_readable(true, 0x919c_0011);
        let denial = request
            .at(&withheld)
            .query(native())
            .execute()
            .err()
            .expect("the pinned Source READ was denied");
        assert_managed_source_denied(denial);
        assert_eq!(callbacks(&setup.calls.native), before);
        assert_eq!(
            request.query(native()).execute().unwrap().rows(),
            head.rows()
        );
    });
}

fn assert_managed_source_denied(denial: WorthQueryApplicationRequestQueryDenial) {
    let WorthQueryApplicationRequestQueryDenial::ManagedIndex(cause) = denial else {
        panic!("{denial:?}")
    };
    assert!(
        matches!(cause.cause(), WorthQueryManagedIndexDenialCause::QueryAdmission(denial)
            if denied_read(denial)),
        "{cause:?}"
    );
}

fn denied_read(denial: &WorthQueryApplicationQueryAdmissionDenial) -> bool {
    denial.kind()
        == WorthQueryApplicationQueryAdmissionDenialKind::Authorization(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::PermissionDenied,
            ),
        )
}

#[test]
fn completed_source_ready_read_rechecks_original_policy_without_provider_callbacks() {
    lifecycle::run(|| {
        let setup = Setup::new();
        let request = setup
            .world
            .runtime()
            .request(&setup.principal, &setup.scope)
            .on_branch(setup.world.current_world());
        let index = request
            .query(completed())
            .open_index::<CompletedIndex>()
            .unwrap();
        request.query(completed()).rebuild_index(&index).unwrap();
        let original = request.query(completed()).execute().unwrap();
        assert_eq!(original.rows().len(), 1);
        let before = callbacks(&setup.calls.completed);
        setup.set_readable(false, 0x919c_0020);
        let denial = request
            .query(completed())
            .execute()
            .err()
            .expect("cached rows cannot replace Source READ permission");
        let WorthQueryApplicationRequestQueryDenial::ManagedIndex(cause) = denial else {
            panic!("{denial:?}")
        };
        assert!(
            matches!(
                cause.cause(),
                WorthQueryManagedIndexDenialCause::SourceVerification {
                    authorization: Some(WorthQueryOperationAuthorizationDenialKind::Refused(
                        WorthQueryOperationAuthorizationRefusalKind::StaleAuthorization
                    )),
                    ..
                }
            ),
            "{cause:?}"
        );
        assert_eq!(callbacks(&setup.calls.completed), before);
        setup.set_readable(true, 0x919c_0021);
        request.query(completed()).rebuild_index(&index).unwrap();
        assert_eq!(
            request.query(completed()).execute().unwrap().rows(),
            original.rows()
        );
        index.close();
    });
}
