//! Relation kind and endpoint roles resolved from the installed operation reads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledPreImageRelationLocus {
    relation: String,
    from: String,
    to: String,
}
impl InstalledPreImageRelationLocus {
    pub fn relation(&self) -> &str {
        &self.relation
    }
    pub fn from(&self) -> &str {
        &self.from
    }
    pub fn to(&self) -> &str {
        &self.to
    }
}
