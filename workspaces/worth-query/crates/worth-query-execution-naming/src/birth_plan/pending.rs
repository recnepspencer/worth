//! Typed inputs to execution-time persistent birth admission.

use std::collections::BTreeMap;

use worth_query_declaration::facade::application_naming::{
    ApplicationNameDiscriminator, ErasedWorthQueryName, WorthQueryName,
};
use worth_relational::facade::transactions::{CreatedEntityRef, CreatedRelationRef};

/// Execution-time specification for one pending named entity birth.
#[derive(Clone, Debug)]
pub struct ExecutionPendingEntityBirth {
    pub created: CreatedEntityRef,
    pub scheme_id: String,
    pub occurrence_key: String,
    pub role_path: String,
    pub parent_names: Vec<ErasedWorthQueryName>,
    pub canonical_discriminator: Vec<u8>,
    pub embedded_name_digests: Vec<[u8; 32]>,
    pub same_occurrence_roles: BTreeMap<[u8; 32], String>,
}

impl ExecutionPendingEntityBirth {
    pub fn new(
        created: CreatedEntityRef,
        scheme_id: impl Into<String>,
        occurrence_key: impl Into<String>,
        role_path: impl Into<String>,
    ) -> Self {
        Self {
            created,
            scheme_id: scheme_id.into(),
            occurrence_key: occurrence_key.into(),
            role_path: role_path.into(),
            parent_names: Vec::new(),
            canonical_discriminator: Vec::new(),
            embedded_name_digests: Vec::new(),
            same_occurrence_roles: BTreeMap::new(),
        }
    }

    pub fn with_parent<K>(mut self, parent: WorthQueryName<K>) -> Self {
        self.parent_names.push(parent.erased());
        self
    }

    pub fn with_discriminator<D: ApplicationNameDiscriminator>(
        mut self,
        discriminator: &D,
    ) -> Self {
        let (bytes, refs) = discriminator.canonical_bytes_with_references();
        self.canonical_discriminator = bytes;
        self.embedded_name_digests = refs;
        self
    }

    /// Declares that an embedded name digest was minted under `referenced_role`
    /// earlier in the exact same occurrence.
    pub fn with_same_occurrence_reference<K>(
        mut self,
        name: WorthQueryName<K>,
        referenced_role: impl Into<String>,
    ) -> Self {
        self.same_occurrence_roles
            .insert(*name.as_bytes(), referenced_role.into());
        self
    }
}

/// Execution-time specification for one pending named relation birth.
#[derive(Clone, Debug)]
pub struct ExecutionPendingRelationBirth {
    pub created: CreatedRelationRef,
    pub scheme_id: String,
    pub occurrence_key: String,
    pub role_path: String,
    pub parent_names: Vec<ErasedWorthQueryName>,
    pub canonical_discriminator: Vec<u8>,
    pub embedded_name_digests: Vec<[u8; 32]>,
    pub same_occurrence_roles: BTreeMap<[u8; 32], String>,
}

impl ExecutionPendingRelationBirth {
    pub fn new(
        created: CreatedRelationRef,
        scheme_id: impl Into<String>,
        occurrence_key: impl Into<String>,
        role_path: impl Into<String>,
    ) -> Self {
        Self {
            created,
            scheme_id: scheme_id.into(),
            occurrence_key: occurrence_key.into(),
            role_path: role_path.into(),
            parent_names: Vec::new(),
            canonical_discriminator: Vec::new(),
            embedded_name_digests: Vec::new(),
            same_occurrence_roles: BTreeMap::new(),
        }
    }

    pub fn with_parent<K>(mut self, parent: WorthQueryName<K>) -> Self {
        self.parent_names.push(parent.erased());
        self
    }

    pub fn with_discriminator<D: ApplicationNameDiscriminator>(
        mut self,
        discriminator: &D,
    ) -> Self {
        let (bytes, refs) = discriminator.canonical_bytes_with_references();
        self.canonical_discriminator = bytes;
        self.embedded_name_digests = refs;
        self
    }

    pub fn with_same_occurrence_reference<K>(
        mut self,
        name: WorthQueryName<K>,
        referenced_role: impl Into<String>,
    ) -> Self {
        self.same_occurrence_roles
            .insert(*name.as_bytes(), referenced_role.into());
        self
    }
}
