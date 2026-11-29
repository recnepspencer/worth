//! Typed decoding of declared domain refusal payloads on custom invariant denials.

use worth_foundational::facade::{AspectValue, ScalarAspectType};
use worth_query_declaration::facade::application_schema::{
    ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
    ApplicationValueDecodeDenial,
};
use worth_relational::facade::runtime::CustomInvariantRefusal;

use super::InvariantViolationFields;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryInvariantRefusalDecodeDenial {
    NoDomainRefusal,
    TypeMismatch { expected: String, observed: String },
    InvalidEncoding,
    InvalidUtf8(std::str::Utf8Error),
    Value(ApplicationValueDecodeDenial),
}

/// The finite, nonzero wire bound of a canonical String value binding.
pub fn canonical_wire_maximum<Binding: ApplicationScalarValueBinding>() -> Option<usize> {
    if Binding::SCALAR_FAMILY != ScalarAspectType::String {
        return None;
    }
    Binding::canonical_contract()
        .and_then(|contract| contract.bounds().maximum_wire_bytes())
        .filter(|maximum| *maximum > 0)
}

pub fn decode_refusal_payload<Binding: ApplicationReadableScalarValueBinding>(
    refusal: &CustomInvariantRefusal,
) -> Result<Binding::Value, WorthQueryInvariantRefusalDecodeDenial> {
    use WorthQueryInvariantRefusalDecodeDenial as Denial;
    let CustomInvariantRefusal::DeclaredValue {
        value_identity,
        bytes,
    } = refusal
    else {
        return Err(Denial::NoDomainRefusal);
    };
    if value_identity != Binding::IDENTITY_NAME {
        return Err(Denial::TypeMismatch {
            expected: Binding::IDENTITY_NAME.to_owned(),
            observed: value_identity.clone(),
        });
    }
    let maximum = canonical_wire_maximum::<Binding>().ok_or(Denial::InvalidEncoding)?;
    if bytes.len() > maximum {
        return Err(Denial::InvalidEncoding);
    }
    let text = std::str::from_utf8(bytes).map_err(Denial::InvalidUtf8)?;
    Binding::decode(&AspectValue::String(text.to_owned().into())).map_err(Denial::Value)
}

/// Decode an application refusal carried by the original Relational invariant fields.
pub fn decode_invariant_fields<Binding: ApplicationReadableScalarValueBinding>(
    fields: &InvariantViolationFields,
) -> Result<Binding::Value, WorthQueryInvariantRefusalDecodeDenial> {
    let refusal = invariant_refusal_payload(fields)
        .ok_or(WorthQueryInvariantRefusalDecodeDenial::NoDomainRefusal)?;
    decode_refusal_payload::<Binding>(refusal)
}

pub fn invariant_refusal_payload(
    fields: &InvariantViolationFields,
) -> Option<&CustomInvariantRefusal> {
    match fields {
        InvariantViolationFields::CustomInvariantViolation { refusal, .. } => Some(refusal),
        InvariantViolationFields::CustomInvariantFailure { cause, .. } => match cause.as_deref()? {
            worth_relational::facade::runtime::CustomInvariantFailureCause::DeclaredValue(
                refusal,
            ) => Some(refusal),
            _ => None,
        },
        _ => None,
    }
}

worth_query_admission::query_denial_report!(WorthQueryInvariantRefusalDecodeDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::NoDomainRefusal => description!(
            "query.runtime.invariant_refusal_decode.no_domain_refusal",
            InvalidInput,
            "Invariant refusal decode: no domain refusal.",
        ),
        Self::TypeMismatch { .. } => description!(
            "query.runtime.invariant_refusal_decode.type_mismatch",
            Conflict,
            "Invariant refusal decode: type mismatch.",
        ),
        Self::InvalidUtf8(_) => description!(
            "query.runtime.invariant_refusal_decode.invalid_utf8",
            InvalidInput,
            "The invariant refusal contains invalid UTF-8.",
        ),
        Self::InvalidEncoding => description!(
            "query.runtime.invariant_refusal_decode.invalid_encoding",
            InvalidInput,
            "Invariant refusal decode: invalid encoding.",
        ),
        Self::Value(..) => description!(
            "query.runtime.invariant_refusal_decode.value",
            InvalidInput,
            "Invariant refusal decode: value.",
        ),
    }
});

impl std::error::Error for WorthQueryInvariantRefusalDecodeDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidUtf8(cause) => Some(cause),
            Self::NoDomainRefusal
            | Self::TypeMismatch { .. }
            | Self::InvalidEncoding
            | Self::Value(_) => None,
        }
    }
}
