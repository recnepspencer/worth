use sha2::{Digest, Sha256};

use crate::filesystem_media::{
    qualification_basis::RootProfileBinding, CapabilitySupport, FilesystemAccessContract,
    FilesystemBackendProfile, FilesystemLocation, MediaCapability,
};

pub(in crate::filesystem_media) fn derive(
    profile: &FilesystemBackendProfile,
    access_contract: FilesystemAccessContract,
) -> RootProfileBinding {
    let support = MediaCapability::ALL.map(|capability| match profile.support(capability) {
        CapabilitySupport::Supported => 1,
        CapabilitySupport::Unsupported => 2,
        CapabilitySupport::Indeterminate => 3,
    });
    let location = match profile.location() {
        FilesystemLocation::Local => 1,
        FilesystemLocation::Remote => 2,
        FilesystemLocation::Unknown => 3,
    };
    let access = match access_contract {
        FilesystemAccessContract::CoordinatedServiceAccount => 1,
    };
    let mut digest = Sha256::new();
    for part in [
        profile.filesystem_type().as_bytes(),
        &profile.allocation_granularity().get().to_le_bytes(),
        &[
            location,
            profile.is_removable() as u8,
            profile.is_read_only() as u8,
            access,
        ],
        &support,
    ] {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part);
    }
    RootProfileBinding {
        contract_version: super::super::qualification_basis::qualification_contract_version(),
        root_identity: profile.root_identity(),
        volume_identity: profile.volume_identity(),
        profile_digest: digest.finalize().into(),
        backend_build_identity: filesystem_media_build_identity(),
        access_contract,
    }
}

/// Digest of the media backend package identity. It is rerun-binding evidence
/// only and grants no operational authority; a compiler or toolchain change
/// never changes it.
pub fn filesystem_media_build_identity() -> [u8; 32] {
    Sha256::new()
        .chain_update(b"worth-store-physical-backend/filesystem-media/v1")
        .chain_update(env!("CARGO_PKG_VERSION").as_bytes())
        .finalize()
        .into()
}
