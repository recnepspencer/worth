use worth_foundational::facade::HomeIdentity;

/// The position of a completed global commit within its Home.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SubstrateSeq(u64);

impl SubstrateSeq {
    pub const fn from_position(position: u64) -> Self {
        Self(position)
    }

    pub const fn position(self) -> u64 {
        self.0
    }
}

/// The exact global revision observed at a snapshot boundary.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ExpectedSubstrateRev {
    home: HomeIdentity,
    sequence: SubstrateSeq,
}

impl ExpectedSubstrateRev {
    /// Binds a position to its issuing Home. A revision carries no permission.
    pub const fn observed(home: HomeIdentity, sequence: SubstrateSeq) -> Self {
        Self { home, sequence }
    }

    pub const fn sequence(self) -> SubstrateSeq {
        self.sequence
    }
}

/// An exact revision carried with the visibility loan it describes.
pub struct SubstrateReadLoan<View> {
    revision: ExpectedSubstrateRev,
    visibility: View,
}

impl<View> SubstrateReadLoan<View> {
    pub const fn new(revision: ExpectedSubstrateRev, visibility: View) -> Self {
        Self {
            revision,
            visibility,
        }
    }

    pub const fn rev(&self) -> ExpectedSubstrateRev {
        self.revision
    }

    pub const fn visibility(&self) -> &View {
        &self.visibility
    }
}
