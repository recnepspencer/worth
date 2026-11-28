use serde::{Deserialize, Serialize};
use worth_foundational::facade::{AspectFieldLocator, AspectKey};

use crate::transactions::data::aspect_field_patch::AspectFieldPatch;

/// Presence policy for an entity aspect field mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AspectMutationMode {
    #[default]
    RequirePresent,
    UpsertOptionalOrNoopClear,
}

/// Field edits name their aspect through the complete field locator.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FieldAuthoringPatch {
    pub field_sets: AspectFieldPatch,
    #[serde(with = "locator_sequence")]
    pub field_clears: Vec<AspectFieldLocator>,
    pub aspect_clears: Vec<AspectKey>,
    pub mode: AspectMutationMode,
}

impl From<AspectFieldPatch> for FieldAuthoringPatch {
    fn from(field_sets: AspectFieldPatch) -> Self {
        Self {
            field_sets,
            ..Self::default()
        }
    }
}

impl FieldAuthoringPatch {
    pub fn is_strict_set_only(&self) -> bool {
        self.mode == AspectMutationMode::RequirePresent
            && self.field_clears.is_empty()
            && self.aspect_clears.is_empty()
    }

    pub(super) fn owned_allocation_capacity_bytes(&self) -> u64 {
        let fields = self.field_clears.iter().fold(
            (self.field_clears.capacity() * std::mem::size_of::<AspectFieldLocator>()) as u64,
            |bytes, locator| bytes.saturating_add(locator.owned_allocation_capacity_bytes() as u64),
        );
        let aspects = self.aspect_clears.iter().fold(
            (self.aspect_clears.capacity() * std::mem::size_of::<AspectKey>()) as u64,
            |bytes, key| bytes.saturating_add(key.owned_allocation_capacity_bytes() as u64),
        );
        self.field_sets
            .owned_allocation_capacity_bytes()
            .saturating_add(fields)
            .saturating_add(aspects)
    }
}

mod locator_sequence {
    use super::*;
    use crate::aspect_wire::serde_canonical_aspect_field_locator as codec;
    use serde::ser::SerializeSeq;

    #[derive(Serialize)]
    struct Borrowed<'a>(#[serde(serialize_with = "codec::serialize")] &'a AspectFieldLocator);

    #[derive(Deserialize)]
    struct Owned(#[serde(deserialize_with = "codec::deserialize")] AspectFieldLocator);

    pub(super) fn serialize<S: serde::Serializer>(
        locators: &[AspectFieldLocator],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(locators.len()))?;
        for locator in locators {
            sequence.serialize_element(&Borrowed(locator))?;
        }
        sequence.end()
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<AspectFieldLocator>, D::Error> {
        struct Locators;
        impl<'de> serde::de::Visitor<'de> for Locators {
            type Value = Vec<AspectFieldLocator>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("canonical field clear locators")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<Self::Value, A::Error> {
                let mut locators = Vec::new();
                while let Some(Owned(locator)) = sequence.next_element()? {
                    locators.push(locator);
                }
                Ok(locators)
            }
        }
        deserializer.deserialize_seq(Locators)
    }
}
