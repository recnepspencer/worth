use std::any::{Any, TypeId};

use crate::portable_identity::WorthQueryPortableTypeIdentity;
use worth_foundational::facade::{AspectValue, ScalarAspectType};

use super::{
    ApplicationFrameIdentity, ApplicationNativeInputDecodeProfile, ApplicationScalarValueBinding,
    ApplicationUnitIdentity, ApplicationValueDecodePosture, ApplicationValueEncodeDenial,
    ApplicationValueIdentityPosture, ApplicationValueSignedAggregatePosture,
    ApplicationValueValidationDenial, ErasedApplicationSignedAggregateDecode,
    ErasedApplicationValueAdmittedDecode, ErasedApplicationValueDecode,
};
use crate::application_schema::ApplicationSchemaMember;

pub type ErasedApplicationValueValidation =
    fn(&dyn Any) -> Result<(), ApplicationValueValidationDenial>;
pub type ErasedApplicationValueEncode =
    fn(&dyn Any) -> Result<AspectValue, ApplicationValueEncodeDenial>;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationFieldBindingLocus {
    entity: String,
    aspect: String,
    field: String,
    #[serde(
        default,
        skip_serializing_if = "ApplicationFieldBindingOwnerKind::is_entity"
    )]
    owner_kind: ApplicationFieldBindingOwnerKind,
}

/// Portable schema ownership. Installation must resolve its actual native binding.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    Ord,
    PartialEq,
    PartialOrd,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum ApplicationFieldBindingOwnerKind {
    #[default]
    Entity,
    Relation,
}

impl ApplicationFieldBindingOwnerKind {
    pub const fn is_entity(&self) -> bool {
        matches!(self, Self::Entity)
    }
}

impl Ord for ApplicationFieldBindingLocus {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.coordinate().cmp(&other.coordinate())
    }
}

impl PartialOrd for ApplicationFieldBindingLocus {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl ApplicationFieldBindingLocus {
    pub fn new(entity: &str, aspect: &str, field: &str) -> Self {
        Self {
            owner_kind: ApplicationFieldBindingOwnerKind::Entity,
            entity: entity.to_owned(),
            aspect: aspect.to_owned(),
            field: field.to_owned(),
        }
    }

    pub fn for_relation(relation: &str, aspect: &str, field: &str) -> Self {
        Self {
            owner_kind: ApplicationFieldBindingOwnerKind::Relation,
            entity: relation.to_owned(),
            aspect: aspect.to_owned(),
            field: field.to_owned(),
        }
    }

    /// Ordered coordinates used by both owned and borrowed catalogue lookup.
    pub fn coordinate(&self) -> (&str, &str, &str, ApplicationFieldBindingOwnerKind) {
        let Self {
            entity,
            aspect,
            field,
            owner_kind,
        } = self;
        (entity, aspect, field, *owner_kind)
    }

    pub const fn owner_kind(&self) -> ApplicationFieldBindingOwnerKind {
        self.owner_kind
    }

    pub fn record_name(&self) -> &str {
        &self.entity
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

#[derive(Clone, Debug)]
pub struct ApplicationFieldBindingRecipe {
    locus: ApplicationFieldBindingLocus,
    binding_identity: WorthQueryPortableTypeIdentity,
    scalar_family: ScalarAspectType,
    unit: Option<ApplicationUnitIdentity>,
    frame: Option<ApplicationFrameIdentity>,
    domain_value: bool,
    secret_field: bool,
    binding_type: TypeId,
    value_type: TypeId,
    validate: ErasedApplicationValueValidation,
    encode: ErasedApplicationValueEncode,
    decode: Option<ErasedApplicationValueDecode>,
    admitted_decode: Option<ErasedApplicationValueAdmittedDecode>,
    supports_admitted_decode: bool,
    identity_capable: bool,
    signed_aggregate_decode: Option<ErasedApplicationSignedAggregateDecode>,
    canonical: Option<super::ApplicationCanonicalValueContract>,
    native_input_admission: Option<ApplicationNativeInputDecodeProfile>,
}

impl ApplicationFieldBindingRecipe {
    pub(crate) fn of<Binding: ApplicationScalarValueBinding>(
        locus: ApplicationFieldBindingLocus,
    ) -> Self {
        let canonical = Binding::canonical_contract();
        Self {
            locus,
            binding_identity: Binding::IDENTITY,
            scalar_family: Binding::SCALAR_FAMILY,
            unit: Binding::UNIT,
            frame: Binding::FRAME,
            domain_value: Binding::DOMAIN_VALUE,
            secret_field: Binding::SECRET_FIELD,
            binding_type: TypeId::of::<Binding>(),
            value_type: TypeId::of::<Binding::Value>(),
            validate: erased_validate::<Binding>,
            encode: erased_encode::<Binding>,
            decode: Binding::Decode::erased_decode(),
            admitted_decode: Binding::Decode::erased_admitted_decode(),
            supports_admitted_decode: Binding::SUPPORTS_ADMITTED_DECODE
                && canonical
                    .as_ref()
                    .is_none_or(|contract| contract.supports_admission()),
            identity_capable: Binding::Identity::CAPABLE,
            signed_aggregate_decode: Binding::SignedAggregate::erased_decode(),
            canonical,
            native_input_admission: Binding::NATIVE_INPUT_ADMISSION,
        }
    }

    pub fn locus(&self) -> &ApplicationFieldBindingLocus {
        &self.locus
    }

    pub fn binding_identity(&self) -> &WorthQueryPortableTypeIdentity {
        &self.binding_identity
    }

    pub const fn canonical_contract(&self) -> Option<&super::ApplicationCanonicalValueContract> {
        self.canonical.as_ref()
    }

    pub const fn scalar_family(&self) -> ScalarAspectType {
        self.scalar_family
    }

    pub const fn unit(&self) -> Option<ApplicationUnitIdentity> {
        self.unit
    }

    pub const fn frame(&self) -> Option<ApplicationFrameIdentity> {
        self.frame
    }
    pub const fn is_domain_value(&self) -> bool {
        self.domain_value
    }

    pub const fn is_secret_field(&self) -> bool {
        self.secret_field
    }

    pub fn binding_type(&self) -> TypeId {
        self.binding_type
    }

    pub fn value_type(&self) -> TypeId {
        self.value_type
    }

    pub const fn validate(&self) -> ErasedApplicationValueValidation {
        self.validate
    }

    pub const fn encode(&self) -> ErasedApplicationValueEncode {
        self.encode
    }

    pub const fn decode(&self) -> Option<ErasedApplicationValueDecode> {
        self.decode
    }

    pub const fn admitted_decode(&self) -> Option<ErasedApplicationValueAdmittedDecode> {
        self.admitted_decode
    }

    pub const fn supports_admitted_decode(&self) -> bool {
        self.supports_admitted_decode && self.admitted_decode.is_some()
    }

    pub const fn identity_capable(&self) -> bool {
        self.identity_capable
    }
    pub const fn signed_aggregate_decode(&self) -> Option<ErasedApplicationSignedAggregateDecode> {
        self.signed_aggregate_decode
    }

    pub const fn native_input_admission(&self) -> Option<ApplicationNativeInputDecodeProfile> {
        self.native_input_admission
    }

    pub(crate) fn has_same_contract(&self, other: &Self) -> bool {
        self.binding_identity == other.binding_identity
            && self.canonical == other.canonical
            && self.scalar_family == other.scalar_family
            && self.unit == other.unit
            && self.frame == other.frame
            && self.domain_value == other.domain_value
            && self.secret_field == other.secret_field
            && self.binding_type == other.binding_type
            && self.value_type == other.value_type
            && self.decode.is_some() == other.decode.is_some()
            && self.supports_admitted_decode == other.supports_admitted_decode
            && self.admitted_decode.is_some() == other.admitted_decode.is_some()
            && self.identity_capable == other.identity_capable
            && self.signed_aggregate_decode.is_some() == other.signed_aggregate_decode.is_some()
            && self.native_input_admission == other.native_input_admission
    }

    pub(crate) fn matches_member(&self, member: &ApplicationSchemaMember) -> bool {
        if let ApplicationSchemaMember::RelationAspect { definition } = member {
            let aspect = definition.parts();
            if self.locus.owner_kind() != ApplicationFieldBindingOwnerKind::Relation
                || self.locus.record_name() != aspect.relation
                || self.locus.aspect() != aspect.aspect
            {
                return false;
            }
            return aspect
                .fields
                .binary_search_by(|field| field.field.as_str().cmp(self.locus.field()))
                .ok()
                .is_some_and(|index| {
                    let field = &aspect.fields[index];
                    self.matches_contract(FieldBindingContract {
                        scalar_family: field.scalar_family,
                        value_type: &field.value_type,
                        unit: field.unit.as_deref(),
                        frame: field.frame.as_deref(),
                        canonical: field.canonical.as_ref(),
                    })
                });
        }
        let ApplicationSchemaMember::Field {
            entity,
            aspect,
            field,
            scalar_family,
            value_type,
            unit,
            frame,
            canonical,
            ..
        } = member
        else {
            return false;
        };
        self.locus.owner_kind().is_entity()
            && self.locus.entity() == entity
            && self.locus.aspect() == aspect
            && self.locus.field() == field
            && self.matches_contract(FieldBindingContract {
                scalar_family: *scalar_family,
                value_type,
                unit: unit.as_deref(),
                frame: frame.as_deref(),
                canonical: canonical.as_ref(),
            })
    }

    fn matches_contract(&self, contract: FieldBindingContract<'_>) -> bool {
        self.scalar_family == contract.scalar_family
            && self.binding_identity.as_str() == contract.value_type
            && self.unit.map(ApplicationUnitIdentity::as_str) == contract.unit
            && self.frame.map(ApplicationFrameIdentity::as_str) == contract.frame
            && self.canonical.as_ref() == contract.canonical
    }
}

struct FieldBindingContract<'a> {
    scalar_family: ScalarAspectType,
    value_type: &'a str,
    unit: Option<&'a str>,
    frame: Option<&'a str>,
    canonical: Option<&'a super::ApplicationCanonicalValueContract>,
}

impl PartialEq for ApplicationFieldBindingRecipe {
    fn eq(&self, other: &Self) -> bool {
        self.locus == other.locus && self.has_same_contract(other)
    }
}

impl Eq for ApplicationFieldBindingRecipe {}

fn erased_validate<Binding: ApplicationScalarValueBinding>(
    value: &dyn Any,
) -> Result<(), ApplicationValueValidationDenial> {
    let value = value.downcast_ref::<Binding::Value>().ok_or_else(|| {
        ApplicationValueValidationDenial::rejected(Binding::IDENTITY, "binding value type mismatch")
    })?;
    Binding::validate(value)
}

fn erased_encode<Binding: ApplicationScalarValueBinding>(
    value: &dyn Any,
) -> Result<AspectValue, ApplicationValueEncodeDenial> {
    let value = value.downcast_ref::<Binding::Value>().ok_or_else(|| {
        ApplicationValueValidationDenial::rejected(Binding::IDENTITY, "binding value type mismatch")
    })?;
    Binding::validate(value)?;
    Binding::encode(value)
}
