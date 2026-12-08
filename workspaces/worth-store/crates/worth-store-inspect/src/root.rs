use std::path::{Path, PathBuf};

use serde::Serialize;
use worth_store_physical_format::{
    maximum_current_root_entries,
    store_namespace::{
        StableStoreIdentity, StoreNamespaceIdentityDecodeError, StoreNamespaceIdentityRecord,
        StoreNamespaceRelativeRole, STORE_NAMESPACE_IDENTITY_RECORD_LENGTH,
    },
    BootstrapCatalog, BootstrapCatalogDenial, DurablePhysicalRootManifest, DurableRootSelector,
    PhysicalRecordFormatDeclaration, RecordArtifactFile, RootManifestDenial,
    RootSelectorDecodeDenial, RootSelectorRole, BOOTSTRAP_CATALOG_BYTES,
    MAXIMUM_ROOT_MANIFEST_FRAME_BYTES, ROOT_SELECTOR_BYTES,
};

use crate::media::Media;
use crate::{InspectionDenial as Denial, InspectionDenialKind as Kind};

pub(crate) struct SelectedRoot {
    pub(crate) store: StableStoreIdentity,
    pub(crate) format: PhysicalRecordFormatDeclaration,
    pub(crate) manifest: DurablePhysicalRootManifest,
    pub(crate) selectors: RootSelectors,
}

#[derive(Debug, Serialize)]
pub struct RootSelectors {
    pub bootstrap_generation: u64,
    pub current_generation: Option<u64>,
    pub previous_generation: Option<u64>,
}

impl SelectedRoot {
    pub(crate) fn read(media: &Media) -> Result<Self, Denial> {
        let bootstrap = read_bootstrap(media)?;
        let store = bootstrap.store_identity();
        let format = bootstrap.format();
        verify_namespace(media, store)?;
        let current = read_selector(media, &bootstrap, RootSelectorRole::Current)?;
        let previous = read_selector(media, &bootstrap, RootSelectorRole::Previous)?;
        let bootstrap_generation = bootstrap.current_root().generation().get();
        if let Some(current) = current {
            let linked = previous.map(|selector| (selector.identity(), selector.root_generation()));
            if current
                .linked_selector()
                .zip(current.linked_root_generation())
                != linked
            {
                return Err(Denial::damaged("root_selector_link"));
            }
        } else if previous.is_some() {
            return Err(Denial::damaged("root_selector_link"));
        }
        // Publication replaces the bootstrap catalog after the selectors.
        // A newer selector is observable as staging until that final effect.
        let manifest = read_manifest(media, format, bootstrap_generation)?;
        Ok(Self {
            store,
            format,
            manifest,
            selectors: RootSelectors {
                bootstrap_generation,
                current_generation: current.map(DurableRootSelector::root_generation),
                previous_generation: previous.map(DurableRootSelector::root_generation),
            },
        })
    }
}

pub(crate) fn record_path(directory: &str, artifact: RecordArtifactFile) -> PathBuf {
    Path::new("families/records")
        .join(directory)
        .join(artifact.canonical_file_name().as_str())
}

fn read_bootstrap(media: &Media) -> Result<BootstrapCatalog, Denial> {
    let subject = "bootstrap_catalog";
    let path = record_path("", RecordArtifactFile::BootstrapCatalog);
    let bytes = media.read(&path, BOOTSTRAP_CATALOG_BYTES, subject)?;
    BootstrapCatalog::decode(&bytes).map_err(|denial| match denial {
        BootstrapCatalogDenial::Frame(frame) => Denial::frame(subject, frame),
        _ => Denial::damaged(subject),
    })
}

fn verify_namespace(media: &Media, store: StableStoreIdentity) -> Result<(), Denial> {
    let subject = "namespace_identity";
    let path: PathBuf = StoreNamespaceRelativeRole::IdentityRecord
        .components()
        .iter()
        .collect();
    let bytes = media.read(&path, STORE_NAMESPACE_IDENTITY_RECORD_LENGTH, subject)?;
    let (record, _) =
        StoreNamespaceIdentityRecord::decode(&bytes).map_err(|denial| match denial {
            StoreNamespaceIdentityDecodeError::UnsupportedEncodingVersion(_)
            | StoreNamespaceIdentityDecodeError::UnsupportedNamespaceVersion(_) => {
                Denial::new(Kind::UnsupportedFormatVersion, subject)
            }
            _ => Denial::damaged(subject),
        })?;
    if record.published_identity() != store {
        return Err(Denial::damaged(subject));
    }
    Ok(())
}

fn read_selector(
    media: &Media,
    bootstrap: &BootstrapCatalog,
    role: RootSelectorRole,
) -> Result<Option<DurableRootSelector>, Denial> {
    let subject = "root_selector";
    let file = match role {
        RootSelectorRole::Current => RecordArtifactFile::CurrentRootSelector,
        RootSelectorRole::Previous => RecordArtifactFile::PreviousRootSelector,
    };
    let bytes = match media.read(&record_path("", file), ROOT_SELECTOR_BYTES, subject) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == Kind::MissingArtifact => return Ok(None),
        Err(error) => return Err(error),
    };
    let selector = DurableRootSelector::decode(&bytes).map_err(|denial| match denial {
        RootSelectorDecodeDenial::Frame(frame) => Denial::frame(subject, frame),
        _ => Denial::damaged(subject),
    })?;
    if selector.role() != role
        || selector.store_identity() != bootstrap.store_identity()
        || selector.format() != bootstrap.format()
    {
        return Err(Denial::damaged(subject));
    }
    Ok(Some(selector))
}

pub(crate) fn read_manifest(
    media: &Media,
    format: PhysicalRecordFormatDeclaration,
    generation: u64,
) -> Result<DurablePhysicalRootManifest, Denial> {
    let subject = "root_manifest";
    let path = record_path("roots", RecordArtifactFile::RootManifest { generation });
    let bytes = media.read(&path, MAXIMUM_ROOT_MANIFEST_FRAME_BYTES, subject)?;
    let (manifest, observed_format) =
        DurablePhysicalRootManifest::decode(&bytes, maximum_current_root_entries(format)).map_err(
            |denial| match denial {
                RootManifestDenial::Frame(frame) => Denial::frame(subject, frame),
                _ => Denial::damaged(subject),
            },
        )?;
    if manifest.generation() != generation || observed_format != format {
        return Err(Denial::damaged(subject));
    }
    Ok(manifest)
}
