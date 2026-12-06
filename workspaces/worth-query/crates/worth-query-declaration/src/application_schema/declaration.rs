use std::marker::PhantomData;

use super::contribution::{
    ApplicationSchemaContributionIdentity, ApplicationSchemaContributionProvenance,
    AuthoredApplicationSchemaContribution,
};
use super::declaration_denial::ApplicationSchemaDeclarationDenial;
use super::member_provenance::ApplicationSchemaMemberProvenance;
use super::principal_binding_reference::ApplicationPrincipalBindingRef;
use super::references::{ApplicationEffectRef, ApplicationOperationRef, ApplicationUnitRef};
use super::schema_identity::ApplicationSchemaIdentity;
use super::schema_member::ApplicationSchemaMember;

mod authorization;
mod components;
mod finalization;
mod owner;
mod selected_aspect;

pub trait ApplicationSchema: Sized + 'static {
    const OWNER: &'static str = "WORTH.application";
    const NAME: &'static str;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial>;

    /// Declares the fragments shared by every branch in this Home.
    fn global_declaration(
    ) -> Result<Option<ApplicationSchemaDeclaration<Self>>, ApplicationSchemaDeclarationDenial> {
        Ok(None)
    }

    fn visit_compensating_action<
        Visitor: crate::application_aftermath::ApplicationCorrectionVisitor<Self>,
    >(
        _source_binding: std::any::TypeId,
        visitor: Visitor,
    ) -> Visitor::Output {
        visitor.unavailable()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ErasedApplicationSchemaDeclaration {
    owner: String,
    name: String,
    major: u32,
    minor: u32,
    identity: ApplicationSchemaIdentity,
    members: Vec<ApplicationSchemaMember>,
    contributions: Vec<ApplicationSchemaContributionProvenance>,
}

impl ErasedApplicationSchemaDeclaration {
    pub(super) fn from_fresh_parts(
        owner: String,
        name: String,
        major: u32,
        minor: u32,
        identity: ApplicationSchemaIdentity,
        members: Vec<ApplicationSchemaMember>,
        contributions: Vec<ApplicationSchemaContributionProvenance>,
    ) -> Self {
        Self {
            owner,
            name,
            major,
            minor,
            identity,
            members,
            contributions,
        }
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn major(&self) -> u32 {
        self.major
    }

    pub const fn minor(&self) -> u32 {
        self.minor
    }

    pub fn identity(&self) -> &ApplicationSchemaIdentity {
        &self.identity
    }

    pub fn members(&self) -> &[ApplicationSchemaMember] {
        &self.members
    }

    pub fn contributions(&self) -> &[ApplicationSchemaContributionProvenance] {
        &self.contributions
    }
}
pub struct ApplicationSchemaDeclaration<Schema> {
    erased: ErasedApplicationSchemaDeclaration,
    pub(super) member_provenance: ApplicationSchemaMemberProvenance,
    owner_declared: bool,
    _schema: PhantomData<fn() -> Schema>,
}

impl<Schema> Clone for ApplicationSchemaDeclaration<Schema> {
    fn clone(&self) -> Self {
        Self {
            erased: self.erased.clone(),
            member_provenance: self.member_provenance.clone(),
            owner_declared: self.owner_declared,
            _schema: PhantomData,
        }
    }
}

impl<Schema> std::fmt::Debug for ApplicationSchemaDeclaration<Schema> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ApplicationSchemaDeclaration")
            .field("erased", &self.erased)
            .finish_non_exhaustive()
    }
}

impl<Schema> PartialEq for ApplicationSchemaDeclaration<Schema> {
    fn eq(&self, other: &Self) -> bool {
        self.erased == other.erased
    }
}

impl<Schema> Eq for ApplicationSchemaDeclaration<Schema> {}

impl<Schema> ApplicationSchemaDeclaration<Schema> {
    pub fn identity(&self) -> &ApplicationSchemaIdentity {
        self.erased.identity()
    }

    pub fn erased(&self) -> &ErasedApplicationSchemaDeclaration {
        &self.erased
    }

    pub fn into_erased(self) -> ErasedApplicationSchemaDeclaration {
        self.erased
    }

    pub fn contributions(&self) -> &[ApplicationSchemaContributionProvenance] {
        self.erased.contributions()
    }

    #[doc(hidden)]
    pub fn member_provenance(&self) -> &ApplicationSchemaMemberProvenance {
        &self.member_provenance
    }
}

#[derive(Clone, Debug)]
pub struct ApplicationSchemaDeclarationBuilder<Schema> {
    owner: &'static str,
    pub(super) name: &'static str,
    major: u32,
    minor: u32,
    members: Vec<ApplicationSchemaMember>,
    contributions: Vec<AuthoredApplicationSchemaContribution>,
    pub(super) member_provenance: ApplicationSchemaMemberProvenance,
    pub(super) principal_fields: super::principal_fields::PrincipalFieldExpectations,
    pub(super) root_scope_keys: super::root_scope_keys::RootScopeKeyExpectations,
    pub(super) correction_fields: super::correction_fields::CorrectionFieldExpectations,
    pub(super) mutation_references: super::mutation_references::MutationReferences,
    pub(super) feature_owner: Option<String>,
    pub(super) refusal: Option<ApplicationSchemaDeclarationDenial>,
    _schema: PhantomData<fn() -> Schema>,
}

impl<Schema> ApplicationSchemaDeclarationBuilder<Schema> {
    pub fn invariant<Invariant>(
        mut self,
        definition: super::ApplicationInvariantDefinition<Schema, Invariant>,
    ) -> Self
    where
        Invariant: super::ApplicationInvariantMarkerIdentity<Schema>,
    {
        let reference = definition.reference();
        let operational = definition.operational();
        self.members
            .push(ApplicationSchemaMember::ApplicationInvariant {
                invariant: reference.identifier().to_owned(),
                major: reference.major(),
                minor: reference.minor(),
                execution_point: definition.execution_point(),
                maximum_work_units: definition.work_budget().maximum_work_units(),
                enforcement: operational.enforcement(),
                required_groups: operational.required_groups().to_vec(),
                read_closure: operational.read_closure().to_vec(),
                applicability: operational.applicability().to_vec(),
                provider: operational.provider().to_owned(),
                cost_posture: operational.cost_posture(),
            });
        self.members
            .extend(definition.managed_index_sources().map(|requirement| {
                ApplicationSchemaMember::InvariantManagedIndexSource {
                    invariant: reference.identifier().to_owned(),
                    execution_point: definition.execution_point(),
                    requirement,
                }
            }));
        self
    }

    #[cfg(test)]
    pub(crate) fn from_test_members(members: Vec<ApplicationSchemaMember>) -> Self {
        Self {
            owner: "WORTH.tests",
            name: "raw-member-builder-proof",
            major: 1,
            minor: 0,
            members,
            contributions: Vec::new(),
            member_provenance: ApplicationSchemaMemberProvenance::default(),
            correction_fields: Default::default(),
            mutation_references: Default::default(),
            principal_fields: Default::default(),
            root_scope_keys: Default::default(),
            feature_owner: None,
            refusal: None,
            _schema: PhantomData,
        }
    }

    pub(super) fn push_member(mut self, member: ApplicationSchemaMember) -> Self {
        self.members.push(member);
        self
    }

    pub(super) fn has_decision_read_scope(
        &self,
        meaning: &super::ApplicationDecisionReadScopeMeaning,
    ) -> bool {
        self.members.iter().any(|member| matches!(member, ApplicationSchemaMember::DecisionReadScope { definition } if definition == meaning))
    }

    pub(super) fn push_member_in_place(&mut self, member: ApplicationSchemaMember) {
        self.members.push(member);
    }

    /// Body-derived contracts restate access; one the operation already declares is not
    /// repeated. Two authored declarations of the same member still refuse as duplicates.
    pub(super) fn push_derived_member(&mut self, member: ApplicationSchemaMember) {
        if !self.members.contains(&member) {
            self.members.push(member);
        }
    }

    /// Keeps the first of each operation access member appended since `first`.
    /// One operation's declared access is a set, so a read, program or
    /// precondition repeated across its included fragments registers once.
    pub(super) fn retain_first_operation_access_since(&mut self, first: usize) {
        let appended = self.members.split_off(first.min(self.members.len()));
        for member in appended {
            let repeated = member.is_operation_access()
                && self
                    .members
                    .get(first..)
                    .is_some_and(|set| set.contains(&member));
            if !repeated {
                self.members.push(member);
            }
        }
    }

    pub(super) fn contribution_member_count(&self) -> usize {
        self.members.len()
    }

    pub(super) fn retain_contribution_closure(
        &mut self,
        identity: ApplicationSchemaContributionIdentity,
        first_member: usize,
        first_access: usize,
    ) {
        let members = self.members[first_member..].to_vec();
        let access = self.member_provenance.fragments.access[first_access..].to_vec();
        self.contributions
            .push(AuthoredApplicationSchemaContribution::new(
                identity, members, access,
            ));
    }

    pub(super) fn extend_contribution_closure(
        &mut self,
        identity: &ApplicationSchemaContributionIdentity,
        first_member: usize,
    ) {
        let members = &self.members[first_member..];
        for contribution in &mut self.contributions {
            contribution.extend_closure(identity, members);
        }
    }

    pub fn for_schema() -> Self
    where
        Schema: ApplicationSchema,
    {
        ApplicationSchemaDeclarationBuilder {
            owner: Schema::OWNER,
            name: Schema::NAME,
            major: Schema::MAJOR,
            minor: Schema::MINOR,
            members: Vec::new(),
            contributions: Vec::new(),
            member_provenance: ApplicationSchemaMemberProvenance::default(),
            correction_fields: Default::default(),
            mutation_references: Default::default(),
            principal_fields: Default::default(),
            root_scope_keys: Default::default(),
            feature_owner: None,
            refusal: None,
            _schema: PhantomData,
        }
    }

    pub fn principal_binding<
        Binding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
    >(
        mut self,
        binding: ApplicationPrincipalBindingRef<
            Schema,
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >,
    ) -> Self {
        self.principal_fields.expect(
            binding.name(),
            [
                &binding.mapping_field_bindings()[0],
                &binding.mapping_field_bindings()[1],
                binding.principal_identity_binding_recipe(),
            ],
        );
        for field in binding.mapping_field_bindings() {
            self.member_provenance.fragments.expect_field(field.clone());
        }
        self.member_provenance
            .fragments
            .expect_field(binding.principal_identity_binding_recipe().clone());
        self.members
            .push(ApplicationSchemaMember::PrincipalBinding {
                binding: binding.name().to_string(),
                mapping_entity: binding.mapping_entity().to_string(),
                identity_aspect: binding.identity_aspect().to_string(),
                identity_field: binding.identity_field().to_string(),
                status_aspect: binding.status_aspect().to_string(),
                status_field: binding.status_field().to_string(),
                target_relation: binding.target_relation().to_string(),
                principal_entity: binding.principal_entity().to_string(),
                principal_identity_aspect: binding.principal_identity_aspect().to_string(),
                principal_identity_field: binding.principal_identity_field().to_string(),
                principal_identity_scalar_family: binding.principal_identity_scalar_family(),
                principal_identity_value_type: binding.principal_identity_value_type().to_string(),
            });
        self
    }

    pub fn unit<Unit>(mut self, unit: ApplicationUnitRef<Schema, Unit>) -> Self {
        self.members.push(ApplicationSchemaMember::Unit {
            unit: unit.name().to_string(),
        });
        self
    }

    pub fn effect<Effect, Payload>(
        mut self,
        effect: ApplicationEffectRef<Schema, Effect, Payload>,
    ) -> Self
    where
        Effect: 'static,
        Payload: 'static,
    {
        self.member_provenance
            .register_effect::<Effect, Payload>(effect.name(), effect.payload_identity());
        self.members.push(ApplicationSchemaMember::Effect {
            effect: effect.name().to_string(),
            payload_type: effect.payload_identity(),
        });
        self
    }
}
