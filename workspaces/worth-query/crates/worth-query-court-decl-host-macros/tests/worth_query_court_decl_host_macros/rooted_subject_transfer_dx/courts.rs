//! Adversarial courts verifying rooted subject transfer (`BWI` -> `ZRH`)
//! across both InMemory and cold Directory close and reopen.
use crate::{test_directory::TestDirectory, time::controlled_at};
use std::error::Error as _;
use worth_query_host::facade::application_discovery::{
    WorthQueryWorkflowObservedState as State, WorthQueryWorkflowReadDenial,
};
use worth_query_host::facade::application_entry::{
    PublishedWorkflowInstanceRef, WorkflowInstanceCancellationOutcome,
    WorthQueryApplicationRequestMutationDenial, WorthQueryWorkflowInstancePreparationDenial,
    WorthQueryWorkflowObservationDenial,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryOperationAuthorizationDenial, WorthQueryOperationAuthorizationDenialKind,
    WorthQueryOperationAuthorizationRefusalKind,
};
use worth_query_host::facade::{WorthQueryHomeCloseOptions, WorthQueryHomeClosePolicyRefused};

use super::program::{caller, Caller, TransferHome, MIRA, SOFIA, TESSA};
use super::workflow::{cancel, enroll, lookup, open_home, publish, transfer};
use super::{at, BWI, ZRH};

fn close_cleanly(home: TransferHome) {
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .map(|closed| closed.reclaim())
        .unwrap_or_else(|denial| match denial {
            WorthQueryHomeClosePolicyRefused::Close(refused) => {
                panic!(
                    "Home closes cleanly: {refused:?}, query: {:?}",
                    refused.query_denial()
                )
            }
            denial => panic!("Home closes cleanly: {denial:?}"),
        });
}

fn ready_instance(
    home: &TransferHome,
    reader: &Caller,
    site: &str,
    dossier: &str,
    enrolled: &PublishedWorkflowInstanceRef,
) -> PublishedWorkflowInstanceRef {
    use WorthQueryWorkflowObservationDenial::Read;
    let found = lookup(home, reader, site, dossier).unwrap_or_else(|denial| match denial {
        Read(WorthQueryWorkflowReadDenial::Authorization(ref cause)) => {
            panic!(
                "{site} lookup of {dossier} failed: {cause:?}, native: {:?}",
                cause.source()
            )
        }
        denial => panic!("{site} lookup of {dossier} failed: {denial:?}"),
    });
    let [(State::Ready, Some(instance))] = found.as_slice() else {
        panic!("expected one ready instance for {dossier}: {found:?}");
    };
    assert_eq!(instance.entity_id(), enrolled.entity_id());
    instance.clone()
}

fn assert_authorization_refused(denial: &WorthQueryOperationAuthorizationDenial) {
    use WorthQueryOperationAuthorizationRefusalKind::{
        CapabilityAuthorizationMissing, CapabilityGrantMissing, PermissionDenied, ScopeMismatch,
    };
    assert!(
        matches!(
            denial.kind(),
            WorthQueryOperationAuthorizationDenialKind::Refused(
                CapabilityAuthorizationMissing
                    | CapabilityGrantMissing
                    | PermissionDenied
                    | ScopeMismatch
            )
        ),
        "{denial:?}"
    );
}

fn assert_lookup_refused(denial: WorthQueryWorkflowObservationDenial) {
    let WorthQueryWorkflowObservationDenial::Read(WorthQueryWorkflowReadDenial::Authorization(
        cause,
    )) = denial
    else {
        panic!("expected authorization refusal: {denial:?}");
    };
    assert_authorization_refused(&cause);
}

fn assert_cancel_refused(denial: WorthQueryWorkflowInstancePreparationDenial) {
    let WorthQueryWorkflowInstancePreparationDenial::RequestAdmission(
        WorthQueryApplicationRequestMutationDenial::Authorization(cause),
    ) = denial
    else {
        panic!("expected authorization refusal: {denial:?}");
    };
    assert_authorization_refused(&cause);
}

#[test]
fn transferred_rooted_subject_cancel_and_lookup_survive_directory_reopen() {
    for (directory, reopen) in [
        (None, false),
        (Some(TestDirectory::new("cancel-live")), false),
        (Some(TestDirectory::new("cancel-reopen")), true),
    ] {
        let clock = controlled_at(at(2026, 12, 2, 9, 0));
        let (home, signing) = open_home(clock.clone(), directory.as_ref().map(TestDirectory::path));
        let schema = home.primary_graph().installed_schema();
        let mira = caller(schema, MIRA);
        let tessa = caller(schema, TESSA);
        let def = publish(&home, &mira, 1);
        let instance = enroll(&home, &def, &tessa, BWI, "NCR-XFER-1", 2);
        transfer(&home, &mira, "NCR-XFER-1", ZRH, 3);
        drop((mira, tessa));

        let (home, _signing) = if reopen {
            close_cleanly(home);
            drop(signing);
            open_home(clock, directory.as_ref().map(TestDirectory::path))
        } else {
            (home, signing)
        };
        let schema = home.primary_graph().installed_schema();
        let mira = caller(schema, MIRA);
        let sofia = caller(schema, SOFIA);

        let instance = ready_instance(&home, &sofia, ZRH, "NCR-XFER-1", &instance);
        assert_lookup_refused(lookup(&home, &mira, BWI, "NCR-XFER-1").unwrap_err());
        assert_cancel_refused(cancel(&home, &mira, BWI, "NCR-XFER-1", &instance, 10).unwrap_err());
        assert_cancel_refused(cancel(&home, &mira, ZRH, "NCR-XFER-1", &instance, 11).unwrap_err());

        let cancelled = cancel(&home, &sofia, ZRH, "NCR-XFER-1", &instance, 12)
            .unwrap_or_else(|e| panic!("ZRH cancel after transfer/reopen failed: {e}"));
        assert!(
            matches!(cancelled, WorkflowInstanceCancellationOutcome::Cancelled(_)),
            "{cancelled:?}"
        );
        drop((mira, sofia, cancelled));
        close_cleanly(home);
    }
}

#[test]
fn repeated_transfer_recovers_only_the_current_root_after_each_directory_reopen() {
    let path = TestDirectory::new("round-trip");
    let clock = controlled_at(at(2026, 12, 2, 11, 0));
    let (home, signing) = open_home(clock.clone(), Some(path.path()));
    let schema = home.primary_graph().installed_schema();
    let mira = caller(schema, MIRA);
    let tessa = caller(schema, TESSA);
    let definition = publish(&home, &mira, 200);
    let subject = "NCR-ROUND-TRIP";
    let untouched = "NCR-UNTOUCHED";
    let instance = enroll(&home, &definition, &tessa, BWI, subject, 201);
    let untouched_instance = enroll(&home, &definition, &tessa, BWI, untouched, 202);
    transfer(&home, &mira, subject, ZRH, 203);
    drop((mira, tessa));
    close_cleanly(home);
    drop(signing);

    let (home, signing) = open_home(clock.clone(), Some(path.path()));
    let schema = home.primary_graph().installed_schema();
    let mira = caller(schema, MIRA);
    let sofia = caller(schema, SOFIA);
    let instance = ready_instance(&home, &sofia, ZRH, subject, &instance);
    assert_lookup_refused(lookup(&home, &mira, BWI, subject).unwrap_err());
    let untouched_instance = ready_instance(&home, &mira, BWI, untouched, &untouched_instance);
    assert_cancel_refused(
        cancel(&home, &sofia, ZRH, untouched, &untouched_instance, 204).unwrap_err(),
    );

    transfer(&home, &sofia, subject, BWI, 205);
    drop((mira, sofia));
    close_cleanly(home);
    drop(signing);

    let (home, signing) = open_home(clock, Some(path.path()));
    let schema = home.primary_graph().installed_schema();
    let mira = caller(schema, MIRA);
    let sofia = caller(schema, SOFIA);
    let tessa = caller(schema, TESSA);
    let instance = ready_instance(&home, &mira, BWI, subject, &instance);
    assert_lookup_refused(lookup(&home, &sofia, ZRH, subject).unwrap_err());
    assert_cancel_refused(cancel(&home, &sofia, BWI, subject, &instance, 206).unwrap_err());
    assert_cancel_refused(cancel(&home, &tessa, BWI, subject, &instance, 207).unwrap_err());
    let cancelled = cancel(&home, &mira, BWI, subject, &instance, 208).unwrap();
    assert!(matches!(
        cancelled,
        WorkflowInstanceCancellationOutcome::Cancelled(_)
    ));
    drop((mira, sofia, tessa, cancelled));
    close_cleanly(home);
    drop(signing);
}
