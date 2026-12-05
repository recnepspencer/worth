use worth_foundational_identities::facade::is_valid_identifier_text;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum WorthQueryOperationEffectFamily {
    Mutation,
    Merge,
    Writeback,
}

impl WorthQueryOperationEffectFamily {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mutation => "mutation",
            Self::Merge => "merge",
            Self::Writeback => "writeback",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct WorthQueryOperationProjectionRole(String);

impl WorthQueryOperationProjectionRole {
    pub fn new(value: impl Into<String>) -> Result<Self, &'static str> {
        let value = value.into();
        if !is_valid_identifier_text(&value) {
            return Err("empty-operation-projection-role");
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum WorthQueryWorkflowValueContract {
    #[default]
    NotRequired,
    Bool,
    I64,
    U64,
    Text,
    EntityIdentity,
    Projection,
    InstalledArtifact(crate::artifact_reference::WorthQueryArtifactContractReference),
}

impl WorthQueryWorkflowValueContract {
    pub fn installed_artifact(
        reference: crate::artifact_reference::WorthQueryArtifactContractReference,
    ) -> Self {
        Self::InstalledArtifact(reference)
    }

    #[doc(hidden)]
    pub const fn canonical_kind(&self) -> &'static str {
        match self {
            Self::NotRequired => "not-required",
            Self::Bool => "bool",
            Self::I64 => "i64",
            Self::U64 => "u64",
            Self::Text => "text",
            Self::EntityIdentity => "entity-identity",
            Self::Projection => "projection",
            Self::InstalledArtifact(_) => "installed-artifact",
        }
    }

    #[doc(hidden)]
    pub fn canonical_token(&self) -> String {
        match self {
            Self::InstalledArtifact(reference) => format!(
                "{}:{}:{}:{}",
                self.canonical_kind(),
                reference.family().as_str(),
                reference.schema_version().get(),
                reference.protocol_version().get()
            ),
            _ => self.canonical_kind().to_string(),
        }
    }
}
