use worth_store_physical_format::integrity::{
    validate_extent_manifest, IntegrityValidatedExtentManifest, PhysicalArtifactScope,
};
use worth_store_physical_format::{
    PersistedRecordIdentity, PhysicalRecordFormatDeclaration, RecordExtentGenerationCell,
};

use super::super::super::admission::require_observed_recovery_source;
use super::super::super::{
    ObservedRecoverySource, RecoveryIntegrityIngressCounters, RecoveryIntegrityIngressRejection,
};

pub(crate) struct IntegrityAdmittedExtentManifest<'media> {
    validated: IntegrityValidatedExtentManifest<'media>,
}

pub(crate) struct ExtentManifestProjection {
    pub record: PersistedRecordIdentity,
    pub extent_cell: RecordExtentGenerationCell,
    pub record_format: PhysicalRecordFormatDeclaration,
    pub logical_bytes: u64,
    pub maximum_frame_bytes: u32,
    pub chunk_count: u32,
    pub alignment: u64,
}

pub(crate) struct AdmittedRecoveryExtentManifest {
    pub projection: ExtentManifestProjection,
    pub membership: worth_store_physical_format::integrity::IntegrityValidatedExtentMembership,
}

pub(crate) fn admit_extent_manifest_projection(
    observed: &ObservedRecoveryArtifact,
    scope: PhysicalArtifactScope,
    trace: &mut super::super::super::RecoveryIntegrityIngressTrace,
) -> Result<AdmittedRecoveryExtentManifest, RecoveryIntegrityIngressRejection> {
    let input = ObservedRecoverySource::complete(observed, scope)
        .input()
        .map_err(|rejection| trace.reject(scope, rejection))?;
    let validation = validate_extent_manifest(input, scope).0;
    let attempt = super::super::super::IntegrityAdmittedRecoveryArtifact::bind_extent_manifest(
        observed,
        scope,
        validation,
        trace.counters_mut(),
    );
    trace.retain(attempt.observation());
    match attempt.into_outcome()? {
        super::super::super::IntegrityAdmittedRecoveryArtifact::ExtentManifest(admitted) => {
            let membership = admitted.membership();
            Ok(AdmittedRecoveryExtentManifest {
                projection: admitted.project(trace.counters_mut()),
                membership,
            })
        }
        _ => unreachable!("extent ingress returns its family-specific admitted variant"),
    }
}

impl<'media> IntegrityAdmittedExtentManifest<'media> {
    pub(crate) const fn membership(
        &self,
    ) -> worth_store_physical_format::integrity::IntegrityValidatedExtentMembership {
        self.validated.membership()
    }

    pub(in crate::integrity_ingress) fn bind(
        source: ObservedRecoverySource<'media>,
        validated: IntegrityValidatedExtentManifest<'media>,
    ) -> Result<Self, RecoveryIntegrityIngressRejection> {
        require_observed_recovery_source(&source, validated.scope(), |input| {
            validated.matches_input(input)
        })?;
        Ok(Self { validated })
    }

    pub(crate) fn project(
        &self,
        counters: &mut RecoveryIntegrityIngressCounters,
    ) -> ExtentManifestProjection {
        counters.record_owner_projection();
        ExtentManifestProjection {
            record: self.validated.record(),
            extent_cell: self.validated.extent_cell(),
            record_format: self.validated.record_format(),
            logical_bytes: self.validated.logical_bytes(),
            maximum_frame_bytes: self.validated.maximum_frame_bytes(),
            chunk_count: self.validated.chunk_count(),
            alignment: self.validated.alignment(),
        }
    }
}

#[cfg(test)]
pub(super) fn owner_valid_compile_contract() {
    fn bind<'media>(
        source: ObservedRecoverySource<'media>,
        validated: IntegrityValidatedExtentManifest<'media>,
    ) {
        let _ = IntegrityAdmittedExtentManifest::bind(source, validated);
    }
    let _ = bind;
}
use worth_store::physical_runtime::ObservedRecoveryArtifact;
