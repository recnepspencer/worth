//! Aspect footprint of the installed authorization path predicates.
use std::collections::BTreeSet;
use worth_foundational::facade::AspectKey;

use super::WorthQueryInstalledAuthorizationRegistry;

impl WorthQueryInstalledAuthorizationRegistry {
    pub fn path_authority_aspects(&self) -> BTreeSet<AspectKey> {
        let conventional = self
            .policies
            .values()
            .flat_map(|policy| policy.relational_paths());
        let capabilities = self
            .capabilities
            .plans()
            .flat_map(|(_, capability)| capability.paths().iter().map(|path| &path.plan));
        let mut aspects = BTreeSet::new();
        for path in conventional.chain(capabilities) {
            for predicate in path.predicates() {
                aspects.insert(predicate.field().aspect().aspect_key().clone());
            }
            for constraint in path.field_constraints() {
                aspects.insert(constraint.left().field().aspect().aspect_key().clone());
                aspects.insert(constraint.right().field().aspect().aspect_key().clone());
            }
        }
        aspects
    }
}
