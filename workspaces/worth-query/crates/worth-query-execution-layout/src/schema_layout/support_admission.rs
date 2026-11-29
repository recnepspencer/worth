use super::WorthQueryPrimaryGraphLayout;
use worth_foundational::facade::{AspectKey, FieldKey};
impl WorthQueryPrimaryGraphLayout {
    pub fn supports_relation(&self, relation: &str) -> bool {
        self.relation(relation).is_some()
    }
    pub fn supports_equality_field(&self, aspect: &AspectKey, field: &FieldKey) -> bool {
        self.field_capabilities
            .get(aspect)
            .and_then(|fields| fields.get(field))
            .is_some_and(|&equality_queryable| equality_queryable)
    }
    pub fn supports_projection_field(&self, aspect: &AspectKey, field: &FieldKey) -> bool {
        self.field_capabilities
            .get(aspect)
            .is_some_and(|fields| fields.contains_key(field))
    }
}
