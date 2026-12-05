use crate::aspects::contracts::AbsenceLaw;
use crate::aspects::evolution::AspectEvolutionPolicy;
use crate::aspects::key_text::KeyText;
use crate::values::ScalarAspectType;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
/// One opaque leaf name. Dots and brackets are literal characters; hierarchy
/// is represented only by separate `CanonicalFieldPath` components.
pub struct FieldKey(KeyText);

impl FieldKey {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        KeyText::new(value).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn owned_retained_bytes(&self) -> usize {
        self.0.owned_retained_bytes()
    }

    /// Retained payload when decoding a key of this UTF-8 byte length.
    pub fn decoded_retained_bytes(text_length: usize) -> Option<usize> {
        KeyText::decoded_retained_bytes(text_length)
    }

    pub(crate) fn clone_allocation_bytes(&self) -> usize {
        self.0.clone_allocation_bytes()
    }

    /// Whether both keys hold the same text allocation.
    pub(crate) fn shares_text_allocation(&self, other: &Self) -> bool {
        self.0.shares_allocation(&other.0)
    }

    pub(crate) fn visit_allocations(
        &self,
        unique: bool,
        owner_birth_seq: Option<u64>,
        kind: crate::aspects::FoundationalAllocationKind,
        visitor: &mut dyn crate::aspects::FoundationalAllocationVisitor,
    ) {
        self.0
            .visit_allocation(unique, owner_birth_seq, kind, visitor);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldRequirement {
    Required,
    Optional,
    Defaulted,
}

impl FieldRequirement {
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Optional => "optional",
            Self::Defaulted => "defaulted",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDeclaration {
    key: FieldKey,
    value_type: ScalarAspectType,
    requirement: FieldRequirement,
    absence: AbsenceLaw,
    evolution: AspectEvolutionPolicy,
    codec: Option<worth_foundational_identities::facade::CanonicalDigestId>,
    record_format: Option<crate::value_shape::CanonicalRecordFormat>,
}

impl FieldDeclaration {
    pub fn new(
        key: FieldKey,
        value_type: ScalarAspectType,
        requirement: FieldRequirement,
        absence: AbsenceLaw,
        evolution: AspectEvolutionPolicy,
    ) -> Option<Self> {
        if !requirement_matches_absence_law(requirement, absence) {
            return None;
        }

        Some(Self {
            key,
            value_type,
            requirement,
            absence,
            evolution,
            codec: None,
            record_format: None,
        })
    }

    pub fn key(&self) -> &FieldKey {
        &self.key
    }

    pub fn value_type(&self) -> ScalarAspectType {
        self.value_type
    }

    pub fn requirement(&self) -> FieldRequirement {
        self.requirement
    }

    pub fn absence(&self) -> AbsenceLaw {
        self.absence
    }

    pub fn evolution(&self) -> AspectEvolutionPolicy {
        self.evolution
    }

    /// Portable representation meaning, separate from its scalar carrier.
    /// This description grants neither decoding nor migration authority.
    pub fn with_codec(
        mut self,
        codec: worth_foundational_identities::facade::CanonicalDigestId,
    ) -> Self {
        self.codec = Some(codec);
        self.record_format = None;
        self
    }

    /// Describe a canonical record codec using the domain's declared format.
    pub fn with_record_codec(
        mut self,
        codec: worth_foundational_identities::facade::CanonicalDigestId,
        format: crate::value_shape::CanonicalRecordFormat,
    ) -> Self {
        self.codec = Some(codec);
        self.record_format = Some(format);
        self
    }

    pub const fn record_format(&self) -> Option<&crate::value_shape::CanonicalRecordFormat> {
        self.record_format.as_ref()
    }

    pub fn has_same_codec(&self, other: &Self) -> bool {
        self.codec == other.codec && self.record_format == other.record_format
    }

    pub const fn codec(&self) -> Option<worth_foundational_identities::facade::CanonicalDigestId> {
        self.codec
    }
}

fn requirement_matches_absence_law(requirement: FieldRequirement, absence: AbsenceLaw) -> bool {
    matches!(
        (requirement, absence),
        (FieldRequirement::Required, AbsenceLaw::Required)
            | (FieldRequirement::Optional, AbsenceLaw::Optional)
            | (FieldRequirement::Defaulted, AbsenceLaw::Defaulted)
    )
}

#[cfg(test)]
mod tests;
