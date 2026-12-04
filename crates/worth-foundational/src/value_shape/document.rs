//! Domain-owned pairing of an admitted document with its original canonical text.
use crate::boundary_protocol::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
use serde::{Deserialize, Serialize};

use super::{CanonicalValue, ValueCodecDenial, ValueDecodeAdmission, ValueDecodeBounds};

/// Stable domain record identity and the exact format its codec admits.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct CanonicalRecordFormat {
    pub record: BoundaryProtocolIdentity,
    pub version: BoundaryProtocolVersion,
}

/// Implement on the actual envelope grammar. Only its domain owner constructs
/// `Document`; adapters borrow its original encoding and delegate both readers.
pub trait CanonicalDocumentCodec: CanonicalValue {
    type Document: 'static;
    const FORMAT: CanonicalRecordFormat;
    const BOUNDS: ValueDecodeBounds;
    fn encoded(document: &Self::Document) -> &str;
    fn read(raw: &str) -> Result<Self::Document, ValueCodecDenial>;
    fn read_admitted(
        raw: &str,
        admission: &mut ValueDecodeAdmission<'_>,
    ) -> Result<Self::Document, ValueCodecDenial>;
}
