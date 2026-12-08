use super::BlobField;
use crate::application_schema::fragment::{BindingSet, Scalar};
use crate::application_schema::{
    ApplicationNativeInputDecodeProfile, ApplicationReadableScalarValueBinding,
    ApplicationScalarValueBinding, ApplicationValueDecodeAvailable, ApplicationValueDecodeDenial,
    ApplicationValueEncodeDenial, ApplicationValueIsNotIdentity,
    ApplicationValueSignedAggregateUnavailable, ApplicationValueValidationDenial,
};
use worth_foundational::facade::{AspectValue, InlineBytes, ScalarAspectType};

#[cfg(test)]
mod tests;

/// The fixed-width binding of a relational blob field.
#[doc(hidden)]
pub struct BlobFieldBinding;

const VERSION: u8 = 1;
const WIRE_BYTES: usize = 1 + 32 + 32 + 8;

impl BlobFieldBinding {
    /// A storage coordinate has no disclosure or attachment authority.
    pub fn stored_object(field: &BlobField) -> &[u8; 32] {
        &field.object
    }

    #[doc(hidden)]
    pub fn describe(object: [u8; 32], digest: [u8; 32], byte_len: u64) -> BlobField {
        BlobField {
            object,
            digest,
            byte_len,
        }
    }
}

impl<Set: BindingSet> Scalar<BlobField> for Set {
    type Binding = BlobFieldBinding;
}

impl ApplicationScalarValueBinding for BlobFieldBinding {
    type Value = BlobField;
    type Unit = ();
    type Decode = ApplicationValueDecodeAvailable;
    type Identity = ApplicationValueIsNotIdentity;
    type SignedAggregate = ApplicationValueSignedAggregateUnavailable;

    const IDENTITY_NAME: &'static str = "worth.blob_ref.v1";
    const SCALAR_FAMILY: ScalarAspectType = ScalarAspectType::InlineBytes;
    const SUPPORTS_ADMITTED_DECODE: bool = true;
    const NATIVE_INPUT_ADMISSION: Option<ApplicationNativeInputDecodeProfile> = Some(
        ApplicationNativeInputDecodeProfile::new(1, 0, WIRE_BYTES as u64, 0),
    );

    fn validate(_: &BlobField) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }

    fn encode(value: &BlobField) -> Result<AspectValue, ApplicationValueEncodeDenial> {
        let mut bytes = Vec::with_capacity(WIRE_BYTES);
        bytes.push(VERSION);
        bytes.extend(value.object);
        bytes.extend(value.digest);
        bytes.extend(value.byte_len.to_le_bytes());
        Ok(AspectValue::InlineBytes(
            InlineBytes::try_new(bytes).expect("a fixed-size blob reference fits inline"),
        ))
    }
}

impl ApplicationReadableScalarValueBinding for BlobFieldBinding {
    fn decode(value: &AspectValue) -> Result<BlobField, ApplicationValueDecodeDenial> {
        let AspectValue::InlineBytes(bytes) = value else {
            return Err(ApplicationValueDecodeDenial::ScalarFamilyMismatch {
                binding_identity: Self::IDENTITY,
                expected: Self::SCALAR_FAMILY,
                observed: value.value_family(),
            });
        };
        let bytes = bytes.as_bytes();
        if bytes.len() != WIRE_BYTES || bytes[0] != VERSION {
            return Err(ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: Self::IDENTITY,
            });
        }
        Ok(BlobField {
            object: bytes[1..33].try_into().expect("fixed object width"),
            digest: bytes[33..65].try_into().expect("fixed digest width"),
            byte_len: u64::from_le_bytes(bytes[65..].try_into().expect("fixed length width")),
        })
    }
}
