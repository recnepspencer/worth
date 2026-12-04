//! Complete descriptive codec identity; typed installation remains the authority.
use super::{
    ApplicationCanonicalValueContract, CanonicalRecordFormat, ValueDecodeBounds, ValueShape,
    WireProtocol,
};
use crate::archive_decode_authority::ArchiveDecodeAuthority;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ApplicationCanonicalValueReferenceParts {
    pub protocol: String,
    pub shape: String,
    pub record_format: Option<CanonicalRecordFormat>,
    pub maximum_wire_bytes: Option<u64>,
    pub maximum_string_bytes: Option<u64>,
    pub maximum_sequence_length: Option<u64>,
    pub maximum_depth: Option<u64>,
    pub supports_admission: bool,
}

impl ApplicationCanonicalValueReferenceParts {
    pub(crate) fn is_structured_json(&self) -> bool {
        match self.protocol.as_str() {
            "worth.canonical-json.v1" => self.record_format.is_none(),
            ApplicationCanonicalValueReference::NATIVE_DOCUMENT_PROTOCOL => {
                self.record_format.is_some()
            }
            _ => false,
        }
    }
}

/// Shape text is the existing ValueShape serializer's complete projection.
/// It describes a codec without supplying a value decoder.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ApplicationCanonicalValueReference {
    parts: ApplicationCanonicalValueReferenceParts,
}

impl ApplicationCanonicalValueReference {
    pub const NATIVE_DOCUMENT_PROTOCOL: &'static str = "worth.native-document-json.v1";
    pub fn from_untrusted_parts(
        _: ArchiveDecodeAuthority,
        parts: ApplicationCanonicalValueReferenceParts,
    ) -> Self {
        Self { parts }
    }

    pub fn parts(&self) -> &ApplicationCanonicalValueReferenceParts {
        &self.parts
    }

    pub fn matches_contract(&self, contract: &ApplicationCanonicalValueContract) -> bool {
        self == &contract.portable_reference()
    }
}

impl ApplicationCanonicalValueContract {
    /// Readmits field metadata from a portable record. The resulting
    /// description still has to match a typed codec at installation.
    pub fn from_archive_reference(
        _: ArchiveDecodeAuthority,
        reference: &ApplicationCanonicalValueReference,
    ) -> Option<Self> {
        let parts = reference.parts();
        let protocol = match (parts.protocol.as_str(), &parts.record_format) {
            ("worth.canonical-json.v1", None) => WireProtocol::StructuredCanonical,
            ("worth.domain-canonical-json.v1", None) => WireProtocol::DomainCanonical,
            ("worth.domain-binary.v1", None) => WireProtocol::DomainBinary,
            (ApplicationCanonicalValueReference::NATIVE_DOCUMENT_PROTOCOL, Some(format)) => {
                WireProtocol::NativeDocument(format.clone())
            }
            _ => return None,
        };
        let width = portable_bound(parts.maximum_wire_bytes)?;
        let bounds = ValueDecodeBounds::from_description(
            width,
            portable_bound(parts.maximum_string_bytes)?,
            portable_bound(parts.maximum_sequence_length)?,
            portable_bound(parts.maximum_depth)?,
        )?;
        let shape: ValueShape = serde_json::from_str(&parts.shape).ok()?;
        if protocol == WireProtocol::DomainBinary
            && (!width.is_some_and(|width| {
                width <= worth_foundational::facade::InlineBytes::MAXIMUM_LENGTH
            }) || parts.maximum_string_bytes.is_some()
                || parts.maximum_sequence_length.is_some()
                || parts.maximum_depth.is_some()
                || !parts.supports_admission
                || !matches!(&shape, ValueShape::Sequence(child)
                    if **child == ValueShape::Primitive(worth_foundational::facade::ValuePrimitive::U8)))
        {
            return None;
        }
        let contract = Self {
            protocol,
            shape,
            bounds,
            supports_admission: parts.supports_admission,
        };
        reference.matches_contract(&contract).then_some(contract)
    }

    pub fn portable_reference(&self) -> ApplicationCanonicalValueReference {
        let bounds = self.bounds();
        ApplicationCanonicalValueReference {
            parts: ApplicationCanonicalValueReferenceParts {
                protocol: self.wire_protocol().to_owned(),
                record_format: self.record_format().cloned(),
                shape: serde_json::to_string(self.shape())
                    .expect("descriptive ValueShape contains only serializable grammar"),
                maximum_wire_bytes: bounds.maximum_wire_bytes().map(|value| value as u64),
                maximum_string_bytes: bounds.maximum_string_bytes().map(|value| value as u64),
                maximum_sequence_length: bounds.maximum_sequence_length().map(|value| value as u64),
                maximum_depth: bounds.maximum_depth().map(|value| value as u64),
                supports_admission: self.supports_admission(),
            },
        }
    }
}

fn portable_bound(bound: Option<u64>) -> Option<Option<usize>> {
    bound.map(usize::try_from).transpose().ok()
}
