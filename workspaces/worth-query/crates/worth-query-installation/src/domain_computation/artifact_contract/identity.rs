use worth_foundational::facade::CanonicalizationRuleVersion;
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryArtifactContentIdentityContract {
    OwnerCanonicalProjection {
        projection_family: String,
        rule_version: CanonicalizationRuleVersion,
    },
    CallerDigestDefined,
}

impl WorthQueryArtifactContentIdentityContract {
    pub fn owner_canonical_projection(
        projection_family: impl Into<String>,
        rule_version: CanonicalizationRuleVersion,
    ) -> Self {
        Self::OwnerCanonicalProjection {
            projection_family: projection_family.into(),
            rule_version,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryArtifactContractIdentity(String);

impl WorthQueryArtifactContractIdentity {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn minted(value: String) -> Self {
        Self(value)
    }
}

pub use worth_query_declaration::artifact_reference::{
    WorthQueryArtifactContractReference, WorthQueryArtifactFamily,
    WorthQueryArtifactFamilyIdentity, WorthQueryArtifactProtocolVersion,
    WorthQueryArtifactSchemaVersion,
};
