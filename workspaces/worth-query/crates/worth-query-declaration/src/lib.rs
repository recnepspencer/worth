//! Canonical Query declaration authority.
//!
//! This package owns authored intent, canonicalization, schema validation,
//! bindings and result shapes. Installation,
//! execution, publication and replay are downstream.
//!
//! Application membership is declared top-down through [`facade::application_schema::fragment`].
//! Aspect identities derive from qualified names; revisions derive from their
//! lowered row shapes and bindings.
//!
//! ```
//! use worth_query_declaration::facade::application_schema::{fragment::{self, *}, *};
//! struct Values;
//! impl BindingSet for Values {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(work: &mut Self::Work<'_>, run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T) -> T { run(work) }
//! }
//! impl Scalar<u64> for Values { type Binding = U64ApplicationValueBinding; }
//! struct Entry;
//! impl Entity for Entry { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited; const NAME: &'static str = "entry"; type Aspects = (Quantity,); type Relations = (); }
//! struct Quantity;
//! impl Aspect for Quantity { const NAME: &'static str = "quantity"; type Row = u64; }
//! struct Example;
//! impl Fragment for Example { type Truth = worth_query_declaration::facade::application_schema::fragment::Branched; const NAME: &'static str = "example"; type Bindings = Values; type Members = (Entry,); }
//! impl ApplicationSchema for Example {
//!     const NAME: &'static str = "example";
//!     fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> { fragment::declare(Self) }
//! }
//! let declaration = Example::declaration().unwrap();
//! assert!(declaration.erased().members().iter().any(|member| matches!(member, ApplicationSchemaMember::Aspect { identity, revision, .. } if identity.0 != 0 && revision.0 != 0)));
//! ```

#![forbid(unsafe_code)]

mod portable_identity;
#[macro_use]
mod portable_identity_macro;
mod application_aftermath;
mod application_capability;
mod application_identity;
#[macro_use]
mod application_identity_macro;
mod application_naming;
#[macro_use]
mod application_naming_macro;
mod application_operation;
mod application_program;
#[macro_use]
mod program_transition;
#[doc(hidden)]
pub mod native_input_capture;
#[macro_use]
mod standing_grants_macro;
mod workflow_controls_macro;
#[macro_use]
mod workflow_read_binding_macro;
#[macro_use]
mod workflow_macro;
#[macro_use]
mod feature_spec_macro;
mod application_query;
mod application_resource;
#[macro_use]
mod application_query_macro;
#[macro_use]
mod query_binding_macro;
#[macro_use]
mod mutation_binding_macro;
#[macro_use]
mod binding_context_macro;
#[macro_use]
mod mutation_scope_macro;
mod application_schema;
#[doc(hidden)]
pub mod artifact_reference;
mod authentication;
mod blobs;
mod conditional;
mod conditional_output;
#[doc(hidden)]
pub mod conditional_installation {
    pub use crate::conditional::installation::*;
}
mod authoring;
mod expression_admission;
#[macro_use]
mod application_capability_macro;
#[macro_use]
mod application_disclosure_classification_macro;
#[macro_use]
mod authentication_identity_macro;
#[macro_use]
mod vocabulary_binding_macro;
mod recurring_vocabulary;
#[macro_use]
mod principal_binding_macro;
#[macro_use]
mod application_operation_macro;
mod aspect_removal_macro;
#[macro_use]
mod value_binding_macro;
mod binary_value_binding_macro;
#[macro_use]
mod structured_value_binding_macro;
#[macro_use]
mod native_scalar_bindings_macro;
#[doc(hidden)]
pub mod archive_decode_authority;
mod binding;
mod branch;
mod canonicalization;
mod diagnostics;
mod domain_computation;
mod identity;
#[path = "canonical_authority.rs"]
mod identity_authority;
#[doc(hidden)]
pub mod lifecycle_effect_derivation_authority;
#[doc(hidden)]
pub mod persistent_name_admission_authority;
mod result_shape;

#[cfg(test)]
mod ability_declaration_tests;
#[cfg(test)]
mod application_schema_tests;
#[cfg(test)]
mod authoring_contract_tests;
#[cfg(test)]
mod binding_contract_tests;
#[cfg(test)]
mod canonical_identity_tests;
#[cfg(test)]
mod canonicalization_normalization_tests;
#[cfg(test)]
mod feature_spec_macro_tests;
#[cfg(test)]
mod principal_binding_tests;

mod cross_branch_projection;
pub mod facade;
