//! Authority and external-effect checks for aftermath installation.

use worth_query_declaration::facade::application_aftermath::{
    DeclaredCorrectionAuthority, PortableApplicationAftermathContract,
};

use super::denial::{
    WorthQueryAftermathInstallationDenial, WorthQueryAftermathInstallationDenialKind,
};
use super::external_effect_contract::InstalledExternalEffectContract;

pub(super) fn validate_axis_pair(
    portable: &PortableApplicationAftermathContract,
    has_reconciliation: bool,
) -> Result<(), WorthQueryAftermathInstallationDenial> {
    match portable.authority() {
        DeclaredCorrectionAuthority::NotCorrectable => {
            if portable.mechanism().is_some() {
                return Err(WorthQueryAftermathInstallationDenial::new(
                    WorthQueryAftermathInstallationDenialKind::MechanismPresentForNotCorrectable,
                    "not-correctable-rejects-mechanism",
                ));
            }
            if has_reconciliation {
                return Err(WorthQueryAftermathInstallationDenial::new(
                    WorthQueryAftermathInstallationDenialKind::ReconciliationForbidden,
                    "not-correctable-rejects-reconciliation",
                ));
            }
            Ok(())
        }
        DeclaredCorrectionAuthority::RuntimeAlone => {
            if portable.mechanism().is_none() {
                return Err(WorthQueryAftermathInstallationDenial::new(
                    WorthQueryAftermathInstallationDenialKind::MechanismRequired,
                    "runtime-alone-requires-mechanism",
                ));
            }
            if has_reconciliation {
                return Err(WorthQueryAftermathInstallationDenial::new(
                    WorthQueryAftermathInstallationDenialKind::ReconciliationForbidden,
                    "runtime-alone-rejects-reconciliation",
                ));
            }
            Ok(())
        }
        DeclaredCorrectionAuthority::RuntimeWithExternalOwner => {
            if portable.mechanism().is_none() {
                return Err(WorthQueryAftermathInstallationDenial::new(
                    WorthQueryAftermathInstallationDenialKind::MechanismRequired,
                    "external-owner-requires-mechanism",
                ));
            }
            if !has_reconciliation {
                return Err(WorthQueryAftermathInstallationDenial::new(
                    WorthQueryAftermathInstallationDenialKind::ReconciliationRequired,
                    "external-owner-requires-reconciliation",
                ));
            }
            Ok(())
        }
    }
}

pub(super) fn escaping_effect_subject(external_effect: &InstalledExternalEffectContract) -> String {
    external_effect.correlation_family().map_or_else(
        || "unspecified-escaping-effect".into(),
        |family| family.as_str().to_owned(),
    )
}
