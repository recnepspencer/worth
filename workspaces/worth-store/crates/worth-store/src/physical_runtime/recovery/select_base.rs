use worth_store_physical_backend::QualifiedFilesystemMedia;
use worth_store_physical_format::{
    DurableRootSelector, PhysicalRecordFormatDeclaration, RecordArtifactFile,
    RootSelectorDecodeDenial, RootSelectorRole,
};

use super::{discover, RecoveryFailureKind, RecoverySelectorReason};

/// The bootstrap catalog is replaced after both selector files. In the
/// interval between those replacements, the previous selector can name the
/// catalog's generation and the current selector can name an unpublished root.
pub(in crate::physical_runtime) fn candidates(
    media: &QualifiedFilesystemMedia,
    format: PhysicalRecordFormatDeclaration,
    published_generation: u64,
) -> Result<Vec<u64>, RecoveryFailureKind> {
    let mut candidates = Vec::with_capacity(2);
    for (artifact, role) in [
        (
            RecordArtifactFile::CurrentRootSelector,
            RootSelectorRole::Current,
        ),
        (
            RecordArtifactFile::PreviousRootSelector,
            RootSelectorRole::Previous,
        ),
    ] {
        let Some(bytes) = discover::read_selector(media, artifact)? else {
            continue;
        };
        let selector = match DurableRootSelector::decode(&bytes) {
            Ok(selector) => selector,
            Err(RootSelectorDecodeDenial::Frame(denial)) => {
                if let Some(unsupported) = discover::unsupported_format(denial) {
                    return Err(unsupported);
                }
                continue;
            }
            Err(_) => continue,
        };
        if selector.store_identity() != media.store_identity() {
            return Err(RecoveryFailureKind::StoreIdentityMismatch);
        }
        if selector.role() == role
            && selector.format() == format
            && selector.identity().get() == selector.root_generation()
            && selector.root_generation() <= published_generation
        {
            candidates.push(selector.root_generation());
        }
    }
    candidates.sort_unstable_by(|left, right| right.cmp(left));
    candidates.dedup();
    if candidates.is_empty() {
        return Err(RecoveryFailureKind::CorruptRootSelector {
            reason: RecoverySelectorReason::NoPublishedSelector,
        });
    }
    Ok(candidates)
}
