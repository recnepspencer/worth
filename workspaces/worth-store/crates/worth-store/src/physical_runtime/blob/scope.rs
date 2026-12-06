use worth_store_security::{
    StoreAdmittedSecurityScope, StoreAuthenticityRequirement, StoreAuthenticityRequirementClass,
    StoreCustodyPosture, StoreKeyScope, StoreKeyVersionPosture, StoreSecurityScopeIdentity,
    StoreTenantScope,
};

/// Store-admitted blob custody scope. Neither a raw fingerprint nor an
/// identity-provider claim can construct this value.
#[derive(Debug, PartialEq, Eq)]
pub struct AdmittedBlobScope {
    identity: StoreSecurityScopeIdentity,
}

/// The admitted security scope's witnesses do not describe blob-chunk
/// custody. Each variant names the first witness that failed, in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmittedBlobScopeDenial {
    WrongKeyScope {
        actual: StoreKeyScope,
    },
    StaleKeyVersionPosture {
        actual: StoreKeyVersionPosture,
    },
    WrongTenantScope {
        actual: StoreTenantScope,
    },
    WrongAuthenticityRequirement {
        actual: StoreAuthenticityRequirement,
    },
    UnsupportedCustodyPosture {
        actual: StoreCustodyPosture,
    },
}

impl AdmittedBlobScope {
    pub fn from_store_security(
        admitted: StoreAdmittedSecurityScope,
    ) -> Result<Self, AdmittedBlobScopeDenial> {
        let witnesses = admitted.witnesses();
        require_blob_key_scope(witnesses.key_scope().key_scope())?;
        require_current_key_version(witnesses.key_version_scope().key_version_posture())?;
        require_blob_tenant_scope(witnesses.tenant_scope().tenant_scope())?;
        require_blob_authenticity(witnesses.authenticity_scope().requirement())?;
        require_supported_blob_custody(witnesses.custody_scope().custody_posture())?;
        Ok(Self {
            identity: admitted.identity(),
        })
    }

    pub(super) fn fingerprint(&self) -> [u8; 32] {
        self.identity.stable_fingerprint()
    }
}

fn require_blob_key_scope(actual: StoreKeyScope) -> Result<(), AdmittedBlobScopeDenial> {
    if actual == StoreKeyScope::BlobChunkEnvelope {
        Ok(())
    } else {
        Err(AdmittedBlobScopeDenial::WrongKeyScope { actual })
    }
}

fn require_current_key_version(
    actual: StoreKeyVersionPosture,
) -> Result<(), AdmittedBlobScopeDenial> {
    if actual == StoreKeyVersionPosture::Current {
        Ok(())
    } else {
        Err(AdmittedBlobScopeDenial::StaleKeyVersionPosture { actual })
    }
}

fn require_blob_tenant_scope(actual: StoreTenantScope) -> Result<(), AdmittedBlobScopeDenial> {
    match actual {
        StoreTenantScope::TenantPhysicalBoundary
        | StoreTenantScope::MultiTenantPhysicalBoundary => Ok(()),
        actual => Err(AdmittedBlobScopeDenial::WrongTenantScope { actual }),
    }
}

fn require_blob_authenticity(
    actual: StoreAuthenticityRequirement,
) -> Result<(), AdmittedBlobScopeDenial> {
    let expected = StoreAuthenticityRequirement::required(
        StoreAuthenticityRequirementClass::AuthenticatedBlobChunk,
    );
    if actual == expected {
        Ok(())
    } else {
        Err(AdmittedBlobScopeDenial::WrongAuthenticityRequirement { actual })
    }
}

fn require_supported_blob_custody(
    actual: StoreCustodyPosture,
) -> Result<(), AdmittedBlobScopeDenial> {
    match actual {
        StoreCustodyPosture::InternalStoreCustody
        | StoreCustodyPosture::ExportPrepared
        | StoreCustodyPosture::Readmitted => Ok(()),
        actual => Err(AdmittedBlobScopeDenial::UnsupportedCustodyPosture { actual }),
    }
}
