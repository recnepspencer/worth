use std::marker::PhantomData;

use worth_foundational::facade::ScalarAspectType;

use super::{ApplicationFieldBindingRecipe, ApplicationPrincipalBindingRequirements};

pub struct ApplicationPrincipalBindingRef<
    Schema,
    Binding,
    Mapping,
    Principal,
    PrincipalIdentity,
    PrincipalIdentityBinding,
> {
    name: &'static str,
    global_source: Option<&'static str>,
    mapping_entity: &'static str,
    identity_aspect: String,
    identity_field: String,
    status_aspect: String,
    status_field: String,
    target_relation: &'static str,
    principal_entity: &'static str,
    principal_identity_aspect: String,
    principal_identity_field: String,
    principal_identity_scalar_family: ScalarAspectType,
    principal_identity_value_type: &'static str,
    principal_identity_binding_recipe: ApplicationFieldBindingRecipe,
    mapping_field_bindings: [ApplicationFieldBindingRecipe; 2],
    _marker: PhantomData<
        fn() -> (
            Schema,
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        ),
    >,
}

impl<Schema, Binding, Mapping, Principal, PrincipalIdentity, PrincipalIdentityBinding> Clone
    for ApplicationPrincipalBindingRef<
        Schema,
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >
{
    fn clone(&self) -> Self {
        Self {
            name: self.name,
            global_source: self.global_source,
            mapping_entity: self.mapping_entity,
            identity_aspect: self.identity_aspect.clone(),
            identity_field: self.identity_field.clone(),
            status_aspect: self.status_aspect.clone(),
            status_field: self.status_field.clone(),
            target_relation: self.target_relation,
            principal_entity: self.principal_entity,
            principal_identity_aspect: self.principal_identity_aspect.clone(),
            principal_identity_field: self.principal_identity_field.clone(),
            principal_identity_scalar_family: self.principal_identity_scalar_family,
            principal_identity_value_type: self.principal_identity_value_type,
            principal_identity_binding_recipe: self.principal_identity_binding_recipe.clone(),
            mapping_field_bindings: self.mapping_field_bindings.clone(),
            _marker: PhantomData,
        }
    }
}

impl<Schema, Binding, Mapping, Principal, PrincipalIdentity, PrincipalIdentityBinding>
    ApplicationPrincipalBindingRef<
        Schema,
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >
{
    #[doc(hidden)]
    pub fn from_requirements(
        name: &'static str,
        requirements: ApplicationPrincipalBindingRequirements<
            Schema,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >,
    ) -> Self {
        let ApplicationPrincipalBindingRequirements {
            mapping_identity,
            mapping_status,
            target,
            principal_identity,
        } = requirements;
        Self {
            name,
            global_source: None,
            mapping_entity: mapping_identity.entity,
            identity_aspect: mapping_identity.aspect,
            identity_field: mapping_identity.field,
            status_aspect: mapping_status.aspect,
            status_field: mapping_status.field,
            target_relation: target.relation,
            principal_entity: target.principal_entity,
            principal_identity_aspect: principal_identity.aspect,
            principal_identity_field: principal_identity.field,
            principal_identity_scalar_family: principal_identity.scalar_family,
            principal_identity_value_type: principal_identity.value_type,
            principal_identity_binding_recipe: principal_identity.binding_recipe,
            mapping_field_bindings: [mapping_identity.recipe, mapping_status.recipe],
            _marker: PhantomData,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Bind this global principal's stable identity to a branch record used by
    /// resource grants. The branch record carries a key and local relations.
    pub fn branch_subject<BranchBinding, Subject, Field>(
        self,
        name: &'static str,
        key: Field,
    ) -> ApplicationPrincipalBindingRef<
        Schema,
        BranchBinding,
        Mapping,
        Subject,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >
    where
        Field: super::fragment::RecordSelection<
            Entity = Subject,
            Value = PrincipalIdentity,
            Binding = PrincipalIdentityBinding,
        >,
        Field::Fragment: super::fragment::Fragment<Truth = super::fragment::Branched>,
    {
        ApplicationPrincipalBindingRef {
            name,
            global_source: Some(self.name),
            mapping_entity: self.mapping_entity,
            identity_aspect: self.identity_aspect,
            identity_field: self.identity_field,
            status_aspect: self.status_aspect,
            status_field: self.status_field,
            target_relation: self.target_relation,
            principal_entity: key.entity(),
            principal_identity_aspect: key.aspect().to_owned(),
            principal_identity_field: key.field().to_owned(),
            principal_identity_scalar_family: key.scalar_family(),
            principal_identity_value_type: key.value_type_name(),
            principal_identity_binding_recipe: key.expected_recipe(),
            mapping_field_bindings: self.mapping_field_bindings,
            _marker: PhantomData,
        }
    }

    pub const fn global_source(&self) -> Option<&'static str> {
        self.global_source
    }

    pub const fn mapping_entity(&self) -> &'static str {
        self.mapping_entity
    }

    pub fn identity_aspect(&self) -> &str {
        &self.identity_aspect
    }

    pub fn identity_field(&self) -> &str {
        &self.identity_field
    }

    pub fn status_aspect(&self) -> &str {
        &self.status_aspect
    }

    pub fn status_field(&self) -> &str {
        &self.status_field
    }

    pub const fn target_relation(&self) -> &'static str {
        self.target_relation
    }

    pub const fn principal_entity(&self) -> &'static str {
        self.principal_entity
    }

    pub fn principal_identity_aspect(&self) -> &str {
        &self.principal_identity_aspect
    }

    pub fn principal_identity_field(&self) -> &str {
        &self.principal_identity_field
    }

    pub const fn principal_identity_scalar_family(&self) -> ScalarAspectType {
        self.principal_identity_scalar_family
    }

    pub const fn principal_identity_value_type(&self) -> &'static str {
        self.principal_identity_value_type
    }

    pub(crate) fn mapping_field_bindings(&self) -> &[ApplicationFieldBindingRecipe; 2] {
        &self.mapping_field_bindings
    }

    pub fn principal_identity_binding_recipe(&self) -> &ApplicationFieldBindingRecipe {
        &self.principal_identity_binding_recipe
    }
}

impl<Schema, Binding, Mapping, Principal, PrincipalIdentity, PrincipalIdentityBinding>
    std::fmt::Debug
    for ApplicationPrincipalBindingRef<
        Schema,
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApplicationPrincipalBindingRef")
            .field("name", &self.name)
            .field("mapping_entity", &self.mapping_entity)
            .field("principal_entity", &self.principal_entity)
            .field("principal_identity_field", &self.principal_identity_field)
            .finish_non_exhaustive()
    }
}
