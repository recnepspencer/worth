use std::any::TypeId;

use worth_foundational::facade::{AspectValue, ScalarAspectType};
use worth_query_declaration::facade::application_schema::{
    ApplicationFieldBindingLocus, ApplicationFieldBindingRecipe, ApplicationFrameIdentity,
    ApplicationNativeInputAdmissionDenial, ApplicationNativeInputDecodeResources,
    ApplicationScalarValueBinding, ApplicationSchemaBindingIdentity, ApplicationUnitIdentity,
    ApplicationValueDecodeDenial, ApplicationValueEncodeDenial, ValueDecodeAdmission,
};
use worth_query_declaration::facade::portable_identity::WorthQueryPortableTypeIdentity;

/// Installed scalar representation for one exact application field locus.
#[derive(Clone, Debug)]
pub struct WorthQueryInstalledApplicationValueBinding {
    schema: ApplicationSchemaBindingIdentity,
    recipe: ApplicationFieldBindingRecipe,
    content: Option<super::content::InstalledContentField>,
}

impl WorthQueryInstalledApplicationValueBinding {
    pub(crate) fn new(
        schema: ApplicationSchemaBindingIdentity,
        recipe: ApplicationFieldBindingRecipe,
    ) -> Self {
        Self {
            schema,
            recipe,
            content: None,
        }
    }

    pub(super) fn with_content(
        mut self,
        content: Option<super::content::InstalledContentField>,
    ) -> Self {
        self.content = content;
        self
    }
    pub fn content_format(
        &self,
    ) -> Option<&worth_query_declaration::facade::application_schema::ApplicationContentBindingRecipe>
    {
        self.content.as_ref().map(|content| content.format.as_ref())
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "Type identity certifies exact binding and value equality; canonical order uses the declared format identity"
    )]
    pub fn matches_content<
        C: worth_query_declaration::facade::application_schema::ApplicationContentBinding,
    >(
        &self,
    ) -> bool {
        let Some(recipe) = self.content_format() else {
            return false;
        };
        let declaration = recipe.declaration();
        recipe.binding_type() == TypeId::of::<C>()
            && recipe.value_type() == TypeId::of::<C::Value>()
            && declaration.identity == *C::IDENTITY.bytes()
            && declaration.name == C::NAME
            && declaration.version == C::VERSION
            && declaration.maximum_frame_bytes == C::MAXIMUM_FRAME_BYTES as u64
    }
    pub fn content_codec(
        &self,
    ) -> Option<worth_foundational_identities::facade::CanonicalDigestId> {
        self.content.as_ref().map(|content| content.codec)
    }
    pub fn schema(&self) -> &ApplicationSchemaBindingIdentity {
        &self.schema
    }

    pub fn locus(&self) -> &ApplicationFieldBindingLocus {
        self.recipe.locus()
    }

    pub fn identity(&self) -> &WorthQueryPortableTypeIdentity {
        self.recipe.binding_identity()
    }

    pub const fn is_secret_field(&self) -> bool {
        self.recipe.is_secret_field()
    }

    pub const fn canonical_contract(
        &self,
    ) -> Option<
        &worth_query_declaration::facade::application_schema::ApplicationCanonicalValueContract,
    > {
        self.recipe.canonical_contract()
    }

    pub const fn scalar_family(&self) -> ScalarAspectType {
        self.recipe.scalar_family()
    }

    pub const fn unit(&self) -> Option<ApplicationUnitIdentity> {
        self.recipe.unit()
    }

    pub const fn frame(&self) -> Option<ApplicationFrameIdentity> {
        self.recipe.frame()
    }

    pub fn value_type(&self) -> TypeId {
        self.recipe.value_type()
    }

    pub fn binding_type(&self) -> TypeId {
        self.recipe.binding_type()
    }

    pub const fn is_readable(&self) -> bool {
        self.recipe.decode().is_some()
    }

    pub const fn supports_admitted_decode(&self) -> bool {
        self.recipe.supports_admitted_decode()
    }

    /// Exact compiled binding/type match, without deriving a second catalogue.
    #[expect(
        clippy::disallowed_methods,
        reason = "Type identity and names serve point lookup or diagnostics; canonical order uses declared identity"
    )]
    pub fn matches_binding<Binding: ApplicationScalarValueBinding>(&self) -> bool {
        self.binding_type() == TypeId::of::<Binding>()
            && self.value_type() == TypeId::of::<Binding::Value>()
            && self.identity() == &Binding::IDENTITY
            && self.scalar_family() == Binding::SCALAR_FAMILY
            && self.unit() == Binding::UNIT
            && self.frame() == Binding::FRAME
    }

    pub const fn admits_native_input(&self) -> bool {
        self.recipe.native_input_admission().is_some()
    }

    pub fn native_input_resources(
        &self,
        value: &AspectValue,
    ) -> Result<ApplicationNativeInputDecodeResources, ApplicationNativeInputAdmissionDenial> {
        let profile = self
            .recipe
            .native_input_admission()
            .ok_or(ApplicationNativeInputAdmissionDenial::InvalidValue)?;
        if value.value_family() != self.recipe.scalar_family() {
            return Err(ApplicationNativeInputAdmissionDenial::InvalidValue);
        }
        let bytes = u64::try_from(value.owned_retained_bytes())
            .map_err(|_| ApplicationNativeInputAdmissionDenial::CapacityOverflow)?;
        profile
            .requirements(bytes)
            .ok_or(ApplicationNativeInputAdmissionDenial::CapacityOverflow)
    }

    pub const fn is_identity(&self) -> bool {
        self.recipe.identity_capable()
    }

    pub const fn is_signed_aggregate(&self) -> bool {
        self.recipe.signed_aggregate_decode().is_some()
    }

    pub fn encode<Value: 'static>(
        &self,
        value: &Value,
    ) -> Result<AspectValue, ApplicationValueEncodeDenial> {
        (self.recipe.encode())(value)
    }

    pub fn decode<Value: 'static>(
        &self,
        value: &AspectValue,
    ) -> Result<Value, ApplicationValueDecodeDenial> {
        let decode = self
            .recipe
            .decode()
            .ok_or(ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: self.recipe.binding_identity().clone(),
            })?;
        decode(value)?
            .downcast::<Value>()
            .map(|value| *value)
            .map_err(|_| ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: self.recipe.binding_identity().clone(),
            })
    }

    /// Reconstruct through the installed owner's admitted dispatch. Canonical
    /// contracts lacking this dispatch cannot enter the installed catalogue.
    #[expect(
        clippy::disallowed_methods,
        reason = "Type identity and names serve point lookup or diagnostics; canonical order uses declared identity"
    )]
    pub fn decode_admitted<Value: 'static>(
        &self,
        value: &AspectValue,
        admission: &mut ValueDecodeAdmission<'_>,
    ) -> Result<Value, ApplicationValueDecodeDenial> {
        let rejected = || ApplicationValueDecodeDenial::CodecRejected {
            binding_identity: self.recipe.binding_identity().clone(),
        };
        if self.value_type() != TypeId::of::<Value>() {
            return Err(rejected());
        }
        let decode = self.recipe.admitted_decode().ok_or_else(rejected)?;
        let mut output: Option<Value> = None;
        decode(value, admission, Some(&mut output))?;
        output.ok_or_else(rejected)
    }

    /// Prove readability through the exact installed admitted decoder. Its
    /// owner performs canonical byte comparison under this original loan.
    pub fn validate_encoded_admitted(
        &self,
        value: &AspectValue,
        admission: &mut ValueDecodeAdmission<'_>,
    ) -> Result<(), ApplicationValueDecodeDenial> {
        let decode = self.recipe.admitted_decode().ok_or_else(|| {
            ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: self.recipe.binding_identity().clone(),
            }
        })?;
        // The owner admits its decoded allocations before construction.
        // Validation needs no output slot or erasure allocation.
        decode(value, admission, None)
    }

    /// Readmits a retained native literal through this exact installed decoder
    /// and validator. This cold binding check does not grant mutation authority.
    pub fn validate_encoded(
        &self,
        value: &AspectValue,
    ) -> Result<(), ApplicationValueDecodeDenial> {
        let decode = self
            .recipe
            .decode()
            .ok_or(ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: self.recipe.binding_identity().clone(),
            })?;
        decode(value).map(|_| ())
    }
}
