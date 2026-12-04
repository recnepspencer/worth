//! Install-time read plan for one principal binding's freshness observations.
//!
//! Every warm commit re-observes the authenticated principal: two mapping
//! field revisions and one projection of the mapping's identity and status,
//! then one revision and one projection of the principal's identity. The
//! projection scopes and authoritative locators those reads name are pure
//! functions of the binding's three field locators, which are fixed when the
//! binding is lowered. The plan owns those locators and builds the derived
//! reads once beside them; a rebound schema lowers a new binding and plan.
use worth_foundational::facade::{AspectFieldLocator, LocatorAuthority};
use worth_relational::facade::runtime::{ProjectionAspectRequirement, ProjectionAspectScope};

#[derive(Debug)]
pub struct WorthQueryPrincipalBindingReadPlan {
    identity_locator: AspectFieldLocator,
    status_locator: AspectFieldLocator,
    principal_identity_locator: AspectFieldLocator,
    mapping_scope: ProjectionAspectScope,
    principal_identity_scope: ProjectionAspectScope,
    identity_revision: AspectFieldLocator,
    status_revision: AspectFieldLocator,
    principal_identity_revision: AspectFieldLocator,
}

impl WorthQueryPrincipalBindingReadPlan {
    pub(super) fn lower(
        identity_locator: AspectFieldLocator,
        status_locator: AspectFieldLocator,
        principal_identity_locator: AspectFieldLocator,
    ) -> Self {
        Self {
            mapping_scope: prepared(ProjectionAspectScope::from_requirements([
                projected_field(&identity_locator),
                projected_field(&status_locator),
            ])),
            principal_identity_scope: prepared(ProjectionAspectScope::from_requirements([
                projected_field(&principal_identity_locator),
            ])),
            identity_revision: authoritative(&identity_locator),
            status_revision: authoritative(&status_locator),
            principal_identity_revision: authoritative(&principal_identity_locator),
            identity_locator,
            status_locator,
            principal_identity_locator,
        }
    }

    /// The mapping's planned identity field.
    pub fn identity_locator(&self) -> &AspectFieldLocator {
        &self.identity_locator
    }

    /// The mapping's planned enabled-status field.
    pub fn status_locator(&self) -> &AspectFieldLocator {
        &self.status_locator
    }

    /// The principal's planned identity field.
    pub fn principal_identity_locator(&self) -> &AspectFieldLocator {
        &self.principal_identity_locator
    }

    /// The mapping record's identity and status fields.
    pub fn mapping_scope(&self) -> &ProjectionAspectScope {
        &self.mapping_scope
    }

    /// The principal record's identity field.
    pub fn principal_identity_scope(&self) -> &ProjectionAspectScope {
        &self.principal_identity_scope
    }

    /// The authoritative locator whose revision fixes the mapping identity.
    pub fn identity_revision(&self) -> &AspectFieldLocator {
        &self.identity_revision
    }

    /// The authoritative locator whose revision fixes the mapping status.
    pub fn status_revision(&self) -> &AspectFieldLocator {
        &self.status_revision
    }

    /// The authoritative locator whose revision fixes the principal identity.
    pub fn principal_identity_revision(&self) -> &AspectFieldLocator {
        &self.principal_identity_revision
    }
}

/// The authoritative counterpart of a planned field locator.
pub fn authoritative(locator: &AspectFieldLocator) -> AspectFieldLocator {
    AspectFieldLocator::new(
        LocatorAuthority::Authoritative,
        locator.aspect().aspect_key().clone(),
        locator.field_path().clone(),
    )
}

fn projected_field(locator: &AspectFieldLocator) -> ProjectionAspectRequirement {
    ProjectionAspectRequirement::fields(
        locator.aspect().aspect_key().clone(),
        locator.field_path().fields().iter().cloned(),
    )
}

/// Canonicalize each requirement's mask once, while the binding is lowered,
/// rather than on whichever warm read first admits the scope. A mask that has
/// no canonical basis still refuses at admission.
fn prepared(scope: ProjectionAspectScope) -> ProjectionAspectScope {
    for requirement in scope.requirements() {
        let _ = requirement.mask_basis();
    }
    scope
}
