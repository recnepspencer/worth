//! Type-declared fragments lowered to the existing flat scalar schema.

mod aspect_selection;
mod catalog;
mod column;
mod column_identity;
mod column_posture;
mod declaration;
mod declared_member;
mod encoded_record;
mod entity_edit;
mod extension;
mod field_encode_refusal;
mod field_handle;
mod field_selection;
mod global_declaration;
mod identity;
mod lowering;
mod membership;
mod native_scalars;
mod one_of;
mod optional_record_edit;
mod owned_relation;
pub(crate) mod provenance;
mod record;
mod record_fields;
mod record_optional;
pub(crate) mod record_presence;
mod record_scalar;
mod record_value;
mod record_write_bundle;
mod references;
mod refusal;
mod relation_field_selection;
mod relation_payload;
mod secret_field;
pub(super) mod truth;
mod truth_requirements;

pub use aspect_selection::{
    aspect, relation_aspect, AspectSelection, AspectSelector, RelationAspectSelection,
};
pub use catalog::{
    AspectDefinition, FragmentCatalog, FragmentDefinition, RecordFieldDefinition,
    RelationDefinition,
};
#[doc(hidden)]
pub use column::WritableRecordColumn;
pub use column::{column_member, Column, ColumnKey, OptionalRecordColumn, RecordColumnMember};
#[doc(hidden)]
pub use column_identity::ColumnIdentity;
pub use column_posture::ColumnPosture;
#[doc(hidden)]
pub use declaration::visit_compensating_action_type;
pub use declaration::{
    declaration_builder, declare, relation_integrity, visit_compensating_action, Aspect, Entity,
    Fragment, NoBindings, Registration, Relation,
};
pub use declared_member::{declared_aspect, DeclaredAspect, DeclaredOneOf};
#[doc(hidden)]
pub use encoded_record::EncodedRecord;
pub use entity_edit::{EntityEdit, FieldEdit};
pub use extension::Extend;
#[doc(hidden)]
pub use extension::OptionalExtensionMembers;
pub use field_encode_refusal::FieldEncodeRefusal;
pub use field_handle::{record_field, RecordField};
pub use field_selection::{select_field, FieldSelection, RecordSelection};
#[doc(hidden)]
pub use global_declaration::{declare_global_fragments, GlobalFragments};
#[doc(hidden)]
pub use lowering::{AspectMembers, FragmentMembers, RelationMembers};
#[doc(hidden)]
pub use lowering::{OptionalWitness, RequiredWitness};
pub use membership::{In, Position};
pub use native_scalars::NativeScalars;
#[doc(hidden)]
pub use one_of::{
    CaseColumn, CaseRows, CaseWitness, GroupWitness, OptionalCaseWitness, OptionalGroupWitness,
};
pub use one_of::{CaseDefinition, GroupDefinition};
pub use one_of::{Exclusive, JoinCases, OneOf, OneOfCaseVisitor, WorthQueryOneOfValue};
#[doc(hidden)]
pub use optional_record_edit::OptionalRecordEdit;
pub use owned_relation::{OwnedRelation, RelationFrom};
pub use provenance::RecordBinding;
pub use record::{field, no_fields, BindingSet, Record, Scalar, Shape};
pub use record_fields::Then;
#[doc(hidden)]
pub use record_write_bundle::{RecordWriteBundle, RecordWriteColumns};
pub use references::{entity, entity_type, relation, relation_type};
pub use refusal::{RecordRefusal, RecordRefusalKind};
pub use relation_field_selection::{
    select_relation_field, RelationFieldSelection, RelationSelection,
};
pub use relation_payload::WithAspects;
#[doc(hidden)]
pub use relation_payload::{PayloadMembers, PayloadWitness};
pub use secret_field::{SecretFieldDeclaration, SecretFieldProjection, SecretFieldValueBinding};
pub use truth::{Branched, DeclaredIn, EntityPlacement, Global, Inherited, TruthClass};
pub use worth_foundational::facade::{
    SecretField, SecretFieldSummary, SecretInput, SecretInputDenial,
};

pub(in crate::application_schema) use catalog::{expand_record_access, RecordAccess};
use identity::native_aspect_key;
pub(crate) use identity::native_aspect_name;
pub(crate) use record_fields::Columns;
pub(crate) use record_value::ValueColumns;
mod blobs;
pub use blobs::BlobFieldColumnSelector;
