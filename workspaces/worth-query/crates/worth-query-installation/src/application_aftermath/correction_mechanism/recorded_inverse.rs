//! Installed field and relation pre-image descriptors.

use worth_query_declaration::facade::application_aftermath::{
    PortablePreImageDemand, PortablePreImageLocus,
};

/// Installed pre-image demand bound by the operation's declared reads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledPreImageDemand {
    output_fields:
        Option<worth_query_declaration::facade::application_aftermath::PortablePreImageFieldOutput>,
    loci: Vec<InstalledPreImageLocus>,
    relations: Vec<super::InstalledPreImageRelationLocus>,
    maximum_encoded_bytes: usize,
}

impl InstalledPreImageDemand {
    pub(crate) fn from_portable(portable: &PortablePreImageDemand) -> Self {
        Self {
            output_fields: portable.output_fields().cloned(),
            loci: portable
                .loci()
                .iter()
                .map(InstalledPreImageLocus::from_portable)
                .collect(),
            relations: portable
                .relations()
                .iter()
                .map(super::InstalledPreImageRelationLocus::from_portable)
                .collect(),
            maximum_encoded_bytes: portable.maximum_encoded_bytes(),
        }
    }

    pub fn relations(&self) -> &[super::InstalledPreImageRelationLocus] {
        &self.relations
    }

    pub fn output_fields(
        &self,
    ) -> Option<&worth_query_declaration::facade::application_aftermath::PortablePreImageFieldOutput>
    {
        self.output_fields.as_ref()
    }

    /// True when the inverse demands no prior truth at all: neither a field
    /// locus nor a relation locus. Only the created-entity inverse is empty;
    /// it derives from the original's outputs instead of a retained pre-image.
    /// A relation-only demand is not empty.
    pub fn is_empty(&self) -> bool {
        self.loci.is_empty() && self.relations.is_empty()
    }

    pub fn loci(&self) -> &[InstalledPreImageLocus] {
        &self.loci
    }

    pub const fn maximum_encoded_bytes(&self) -> usize {
        self.maximum_encoded_bytes
    }
}

/// Exact application field identity sealed into an installed inverse demand.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledPreImageLocus {
    entity: String,
    aspect: String,
    field: String,
}

impl InstalledPreImageLocus {
    fn from_portable(portable: &PortablePreImageLocus) -> Self {
        Self {
            entity: portable.entity().to_owned(),
            aspect: portable.aspect().to_owned(),
            field: portable.field().to_owned(),
        }
    }

    pub fn entity(&self) -> &str {
        &self.entity
    }

    pub fn aspect(&self) -> &str {
        &self.aspect
    }

    pub fn field(&self) -> &str {
        &self.field
    }
}
