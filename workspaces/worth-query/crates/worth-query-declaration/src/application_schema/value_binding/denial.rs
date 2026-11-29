use crate::portable_identity::WorthQueryPortableTypeIdentity;
use worth_foundational::facade::ScalarAspectType;

/// Domain validation rejected a value at its entry-local binding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationValueValidationDenial {
    binding_identity: WorthQueryPortableTypeIdentity,
    reason: &'static str,
}

impl ApplicationValueValidationDenial {
    pub fn rejected(
        binding_identity: WorthQueryPortableTypeIdentity,
        reason: &'static str,
    ) -> Self {
        Self {
            binding_identity,
            reason,
        }
    }

    pub const fn binding_identity(&self) -> &WorthQueryPortableTypeIdentity {
        &self.binding_identity
    }

    pub const fn reason(&self) -> &'static str {
        self.reason
    }
}

impl std::fmt::Display for ApplicationValueValidationDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("application value validation refused")
    }
}

impl std::error::Error for ApplicationValueValidationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

/// Encoding failed before a value could enter Foundational scalar meaning.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationValueEncodeDenial {
    Canonical {
        binding_identity: WorthQueryPortableTypeIdentity,
        cause: worth_foundational::facade::ValueCodecDenial,
    },
    Validation(ApplicationValueValidationDenial),
    CodecRejected {
        binding_identity: WorthQueryPortableTypeIdentity,
        reason: &'static str,
    },
}

impl ApplicationValueEncodeDenial {
    /// Heap storage of the encoding refusal's owned identity metadata.
    pub fn retained_heap_bytes(&self) -> usize {
        match self {
            Self::Validation(ApplicationValueValidationDenial {
                binding_identity,
                reason: _,
            })
            | Self::Canonical {
                binding_identity, ..
            }
            | Self::CodecRejected {
                binding_identity,
                reason: _,
            } => binding_identity.retained_heap_bytes(),
        }
    }

    pub const fn binding_identity(&self) -> &WorthQueryPortableTypeIdentity {
        match self {
            Self::Validation(denial) => denial.binding_identity(),
            Self::Canonical {
                binding_identity, ..
            }
            | Self::CodecRejected {
                binding_identity, ..
            } => binding_identity,
        }
    }
}

impl std::fmt::Display for ApplicationValueEncodeDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("application value encoding refused")
    }
}

impl std::error::Error for ApplicationValueEncodeDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Canonical { cause, .. } => Some(cause),
            Self::Validation(cause) => Some(cause),
            Self::CodecRejected { .. } => None,
        }
    }
}

impl From<ApplicationValueValidationDenial> for ApplicationValueEncodeDenial {
    fn from(denial: ApplicationValueValidationDenial) -> Self {
        Self::Validation(denial)
    }
}

/// Decoding failed without manufacturing a domain value or permissive default.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationValueDecodeDenial {
    Canonical {
        binding_identity: WorthQueryPortableTypeIdentity,
        cause: worth_foundational::facade::ValueCodecDenial,
    },
    ScalarFamilyMismatch {
        binding_identity: WorthQueryPortableTypeIdentity,
        expected: ScalarAspectType,
        observed: ScalarAspectType,
    },
    CodecRejected {
        binding_identity: WorthQueryPortableTypeIdentity,
    },
    Validation(ApplicationValueValidationDenial),
}

impl ApplicationValueDecodeDenial {
    pub const fn binding_identity(&self) -> &WorthQueryPortableTypeIdentity {
        match self {
            Self::ScalarFamilyMismatch {
                binding_identity, ..
            }
            | Self::CodecRejected { binding_identity }
            | Self::Canonical {
                binding_identity, ..
            } => binding_identity,
            Self::Validation(denial) => denial.binding_identity(),
        }
    }
}

impl From<ApplicationValueValidationDenial> for ApplicationValueDecodeDenial {
    fn from(denial: ApplicationValueValidationDenial) -> Self {
        Self::Validation(denial)
    }
}

impl std::fmt::Display for ApplicationValueEncodeDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Canonical { .. } => "The canonical value encoder refused the value.",
            Self::Validation(_) => "The value failed validation.",
            Self::CodecRejected { .. } => "The declared value codec refused the value.",
        })
    }
}

impl std::error::Error for ApplicationValueEncodeDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Canonical { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

impl std::fmt::Display for ApplicationValueDecodeDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("The application value could not be decoded.")
    }
}

impl std::error::Error for ApplicationValueDecodeDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Canonical { cause, .. } => Some(cause),
            _ => None,
        }
    }
}
