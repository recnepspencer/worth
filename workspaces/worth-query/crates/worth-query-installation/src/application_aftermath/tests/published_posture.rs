//! Published posture and axis-pair installation evidence.

use worth_query_declaration::facade::application_aftermath::{
    DeclaredApplicationAftermathContract, DeclaredReconciliationProcedure,
};
use worth_query_declaration::facade::application_schema::fragment::select_field;

use super::super::{PublishedAftermathPosture, WorthQueryAftermathInstallationDenialKind};
use super::{binding, compensation, digest, recorded_inverse, AftermathInstall, Balance};

#[test]
fn recorded_inverse_cannot_install_even_with_complete_declared_reads() {
    let refusal = AftermathInstall::new(binding(digest(1), digest(2), 1), "freeze-account")
        .reads(select_field::<_, _, _, u64, _, _>(
            super::AftermathFields,
            super::Account,
            super::State,
            "balance",
        ))
        .install(DeclaredApplicationAftermathContract::runtime_alone(
            recorded_inverse(select_field::<_, _, _, u64, _, _>(
                super::AftermathFields,
                super::Account,
                super::State,
                "balance",
            )),
        ))
        .expect_err("installation must refuse inverse undo");
    assert_eq!(
        refusal.kind(),
        WorthQueryAftermathInstallationDenialKind::InverseUndoUnsupported
    );
    assert_eq!(refusal.subject(), "freeze-account");
}

#[test]
fn runtime_alone_compensation_publishes_compensatable() {
    let installed = AftermathInstall::new(binding(digest(3), digest(4), 1), "disburse")
        .install(DeclaredApplicationAftermathContract::runtime_alone(
            compensation(),
        ))
        .expect("compensation installs");
    assert_eq!(
        installed.published_posture(),
        PublishedAftermathPosture::Compensatable
    );
}

#[test]
fn external_owner_publishes_reconcilable() {
    let installed = AftermathInstall::new(binding(digest(5), digest(6), 1), "notify-death")
        .install(
            DeclaredApplicationAftermathContract::runtime_with_external_owner(
                compensation(),
                DeclaredReconciliationProcedure::new("confirm-death-notice"),
            ),
        )
        .expect("reconcilable installs");
    assert_eq!(
        installed.published_posture(),
        PublishedAftermathPosture::Reconcilable
    );
    assert_eq!(
        installed
            .reconciliation()
            .expect("external-owner aftermath retains reconciliation")
            .procedure_slot(),
        "confirm-death-notice"
    );
}

#[test]
fn not_correctable_publishes_irreversible() {
    let installed = AftermathInstall::new(binding(digest(7), digest(8), 1), "release-estate")
        .install(DeclaredApplicationAftermathContract::not_correctable())
        .expect("irreversible installs");
    assert_eq!(
        installed.published_posture(),
        PublishedAftermathPosture::Irreversible
    );
}

#[test]
fn authority_axis_drift_changes_installed_identity() {
    let package = digest(9);
    let schema = digest(10);
    let left = AftermathInstall::new(binding(package, schema, 1), "same-operation")
        .install(DeclaredApplicationAftermathContract::runtime_alone(
            compensation(),
        ))
        .unwrap();
    let right = AftermathInstall::new(binding(package, schema, 1), "same-operation")
        .install(
            DeclaredApplicationAftermathContract::runtime_with_external_owner(
                compensation(),
                DeclaredReconciliationProcedure::new("confirm"),
            ),
        )
        .unwrap();
    assert_ne!(left.identity().bytes(), right.identity().bytes());
}

#[test]
fn external_effect_allows_compensation_twin() {
    let installed = AftermathInstall::new(binding(digest(15), digest(16), 1), "wire-instruction")
        .escaping()
        .install(DeclaredApplicationAftermathContract::runtime_alone(
            compensation(),
        ))
        .expect("escaping effect may install as compensatable");
    assert_eq!(
        installed.published_posture(),
        PublishedAftermathPosture::Compensatable
    );
}
