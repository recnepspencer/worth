//! Names and coordinates a caller authors or reads back.

use crate::NameDenial;

macro_rules! authored_name {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name(String);

        impl $name {
            pub fn new(name: &str) -> Result<Self, NameDenial> {
                if name.is_empty() {
                    return Err(NameDenial::Empty);
                }
                Ok(Self(name.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

authored_name!(
    /// A durable branch of a product.
    BranchName
);
authored_name!(
    /// An immutable tag on a Home frontier.
    TagName
);
authored_name!(
    /// A product whose head is moved by publication.
    ProductName
);

impl ProductName {
    pub fn main() -> Self {
        Self("main".to_owned())
    }
}

/// The caller's identity for one operation. The same key repeats it safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdempotencyKey(pub [u8; 16]);

/// A product head's movement count, used as an expected-head check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductRevision(pub(crate) u64);

/// A disclosed commit coordinate. It grants no read or write authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRefValue(pub(crate) [u8; 32]);

macro_rules! issued_identity {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name(pub(crate) [u8; 32]);
    };
}

issued_identity!(
    /// A merge proposal.
    ProposalId
);
issued_identity!(
    /// A durable merge session.
    MergeSessionId
);
issued_identity!(
    /// The exact content a reviewer saw.
    ReviewDigest
);
issued_identity!(
    /// The exact migration a dry run executed.
    MigrationPlanDigest
);
