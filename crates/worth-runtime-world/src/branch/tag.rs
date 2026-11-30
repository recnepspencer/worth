//! An immutable name for one exact product revision and Home frontier.
use super::{ProductBranchName, ProductBranchNameDenial};
use crate::retention::frontier_pin::{HomeRootManifest, PinId};

/// Every tag's reference is named under this prefix, and nothing else is.
pub const TAG_REFERENCE_PREFIX: &str = "refs/tags/";

/// A tag's own name. Tagging it again refuses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagName(ProductBranchName);

impl TagName {
    pub fn try_new(name: impl AsRef<str>) -> Result<Self, ProductBranchNameDenial> {
        let name = name.as_ref();
        ProductBranchName::try_new(name)?;
        ProductBranchName::try_new(format!("{TAG_REFERENCE_PREFIX}{name}")).map(Self)
    }

    /// The tag a reference of this name is, if it is one.
    pub fn of_reference(reference: &ProductBranchName) -> Option<Self> {
        reference
            .as_str()
            .starts_with(TAG_REFERENCE_PREFIX)
            .then(|| Self(reference.clone()))
    }

    pub fn as_str(&self) -> &str {
        &self.0.as_str()[TAG_REFERENCE_PREFIX.len()..]
    }

    /// The name of the reference that carries the tag.
    pub const fn reference(&self) -> &ProductBranchName {
        &self.0
    }
}

/// One atomic whole-Home frontier, by its sealed manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HomeFrontierId {
    home_incarnation: u64,
    sequence: u64,
    manifest_digest: [u8; 32],
}

impl HomeFrontierId {
    pub const fn of(manifest: &HomeRootManifest) -> Self {
        Self {
            home_incarnation: manifest.home_incarnation().get(),
            sequence: manifest.frontier_sequence(),
            manifest_digest: manifest.manifest_digest(),
        }
    }

    pub(crate) const fn from_recorded(
        home_incarnation: u64,
        sequence: u64,
        manifest_digest: [u8; 32],
    ) -> Self {
        Self {
            home_incarnation,
            sequence,
            manifest_digest,
        }
    }

    pub const fn home_incarnation(&self) -> u64 {
        self.home_incarnation
    }

    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    pub const fn manifest_digest(&self) -> &[u8; 32] {
        &self.manifest_digest
    }
}

/// What a tag binds, fixed when it was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontierTag {
    frontier: HomeFrontierId,
    /// The Home retention pin that keeps the frontier. It never expires.
    pin: PinId,
    tagged_ref: u64,
    product_revision: u64,
}

impl FrontierTag {
    pub(crate) const fn new(
        frontier: HomeFrontierId,
        pin: PinId,
        tagged_ref: u64,
        product_revision: u64,
    ) -> Self {
        Self {
            frontier,
            pin,
            tagged_ref,
            product_revision,
        }
    }

    pub const fn frontier(&self) -> &HomeFrontierId {
        &self.frontier
    }

    pub const fn pin(&self) -> PinId {
        self.pin
    }

    /// The occurrence of the branch whose head was tagged.
    pub const fn tagged_ref(&self) -> u64 {
        self.tagged_ref
    }

    /// That branch's revision when it was tagged.
    pub const fn product_revision(&self) -> u64 {
        self.product_revision
    }
}
