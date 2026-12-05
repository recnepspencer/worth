//! Installation of declared aftermath contracts.

use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_declaration::facade::application_aftermath::{
    DeclaredCorrectionDisclosure, PortableCorrectionMechanism,
};

use super::canonical_basis::{prepare_aftermath_basis, WorthQueryAftermathCanonicalArtifact};
use super::correction_authority::InstalledCorrectionAuthority;
use super::correction_mechanism::InstalledCorrectionMechanism;
use super::denial::{
    WorthQueryAftermathInstallationDenial, WorthQueryAftermathInstallationDenialKind,
};
use super::external_effect_contract::InstalledExternalEffectPosture;
use super::install_validation::validate_axis_pair;
use super::published_posture::{derive_published_posture, PublishedAftermathPosture};
use super::reconciliation::WorthQueryInstalledReconciliationProcedure;
use super::recovery_contract::InstalledAftermathRecoveryContract;

/// Opaque installed aftermath identity retained from the Foundational digest.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct WorthQueryInstalledAftermathIdentity(CanonicalDigestId);

impl WorthQueryInstalledAftermathIdentity {
    pub const fn digest(&self) -> &CanonicalDigestId {
        &self.0
    }

    pub const fn bytes(&self) -> &[u8; 32] {
        self.0.bytes()
    }

    pub fn render_support_hex(&self) -> String {
        self.0.render_hex()
    }
}

/// Installed aftermath contract for one mutation operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryInstalledAftermathContract {
    identity: WorthQueryInstalledAftermathIdentity,
    authority: InstalledCorrectionAuthority,
    mechanism: Option<InstalledCorrectionMechanism>,
    correction_disclosure: Option<DeclaredCorrectionDisclosure>,
    completed_external_reconciliation: Option<
        worth_query_declaration::facade::application_aftermath::DeclaredReconciliationProcedure,
    >,
    external_effect: InstalledExternalEffectPosture,
    published_posture: PublishedAftermathPosture,
    recovery: InstalledAftermathRecoveryContract,
    reconciliation: Option<WorthQueryInstalledReconciliationProcedure>,
    canonical: WorthQueryAftermathCanonicalArtifact,
    operation_slot: String,
    compatibility_generation: u64,
}

impl WorthQueryInstalledAftermathContract {
    pub const fn identity(&self) -> &WorthQueryInstalledAftermathIdentity {
        &self.identity
    }

    pub const fn authority(&self) -> InstalledCorrectionAuthority {
        self.authority
    }

    pub const fn mechanism(&self) -> Option<&InstalledCorrectionMechanism> {
        self.mechanism.as_ref()
    }

    pub const fn correction_disclosure(&self) -> Option<&DeclaredCorrectionDisclosure> {
        self.correction_disclosure.as_ref()
    }
    pub const fn completed_external_reconciliation(
        &self,
    ) -> Option<
        &worth_query_declaration::facade::application_aftermath::DeclaredReconciliationProcedure,
    > {
        self.completed_external_reconciliation.as_ref()
    }

    pub const fn external_effect(&self) -> &InstalledExternalEffectPosture {
        &self.external_effect
    }

    pub const fn published_posture(&self) -> PublishedAftermathPosture {
        self.published_posture
    }

    pub const fn recovery(&self) -> InstalledAftermathRecoveryContract {
        self.recovery
    }

    pub const fn reconciliation(&self) -> Option<&WorthQueryInstalledReconciliationProcedure> {
        self.reconciliation.as_ref()
    }

    pub const fn canonical(&self) -> &WorthQueryAftermathCanonicalArtifact {
        &self.canonical
    }

    pub fn operation_slot(&self) -> &str {
        &self.operation_slot
    }

    pub const fn compatibility_generation(&self) -> u64 {
        self.compatibility_generation
    }
}

/// Install one declared aftermath contract for an application operation.
///
/// Package identity, schema identity, generation, and operation slot are taken
/// from the binding and operation already under compilation. The escaping
/// posture comes from that same operation's external-effect contract.
pub(crate) fn install_application_aftermath(
    operation: &impl crate::application_operation::WorthQueryOperationAftermathInstallationSource,
) -> Result<Option<WorthQueryInstalledAftermathContract>, WorthQueryAftermathInstallationDenial> {
    let Some(portable) = operation.portable_aftermath() else {
        return Ok(None);
    };
    let binding = operation.binding();
    let operation_slot = operation.operation();
    let external_effect = operation.external_effect();
    let compatibility_generation = binding.generation();
    let reconciliation = operation
        .portable_reconciliation()
        .map(WorthQueryInstalledReconciliationProcedure::from_portable);
    validate_axis_pair(portable, reconciliation.is_some())?;
    let mechanism = match portable.mechanism() {
        Some(PortableCorrectionMechanism::Compensation(declared)) => Some(
            InstalledCorrectionMechanism::from_declared_compensation(declared),
        ),
        Some(PortableCorrectionMechanism::RecordedInverse(_)) => {
            return Err(WorthQueryAftermathInstallationDenial::new(
                WorthQueryAftermathInstallationDenialKind::InverseUndoUnsupported,
                operation_slot,
            ));
        }
        None => None,
    };
    let canonical = prepare_aftermath_basis(
        binding,
        operation_slot,
        portable,
        reconciliation.as_ref(),
        external_effect,
    )?;
    let authority = InstalledCorrectionAuthority::from(portable.authority());
    let published_posture = derive_published_posture(authority, mechanism.as_ref())?;
    let recovery = InstalledAftermathRecoveryContract::for_posture(published_posture);
    Ok(Some(WorthQueryInstalledAftermathContract {
        identity: WorthQueryInstalledAftermathIdentity(*canonical.digest()),
        authority,
        mechanism,
        correction_disclosure: portable
            .correction_binding()
            .map(|binding| binding.disclosure().clone()),
        completed_external_reconciliation: portable
            .correction_binding()
            .and_then(|binding| binding.completed_external_reconciliation())
            .cloned(),
        external_effect: InstalledExternalEffectPosture::from_operation_contract(external_effect),
        published_posture,
        recovery,
        reconciliation,
        canonical,
        operation_slot: operation_slot.to_owned(),
        compatibility_generation,
    }))
}
