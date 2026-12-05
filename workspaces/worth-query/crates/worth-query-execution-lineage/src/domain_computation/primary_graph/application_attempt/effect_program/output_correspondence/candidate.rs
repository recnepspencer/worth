pub mod birth;
pub mod completion;
pub mod contract;
pub mod projection;
pub mod sealing;
pub mod succession;

use crate::equality_type_id::EqualityTypeId as TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_query_declaration::facade::application_operation::ApplicationMutationOutputRoleCardinality;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::transactions::{CommitResult, EntityReference};

use contract::{ExpectedOutputBinding, ExpectedOutputFamily};

use super::{
    CommittedOutputBinding, OutputRoleUse, WorthQueryApplicationOutputCorrespondence,
    WorthQueryApplicationOutputPosture, WorthQueryApplicationOutputRoleNameDenial,
};
use crate::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryApplicationEffectEntity;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;
/// Borrowed evidence that the target was issued by an effect program.
#[doc(hidden)]
pub struct OutputBindingTarget<'a> {
    reference: &'a EntityReference,
    entity: &'a str,
    program: &'a Arc<()>,
    created_effect: Option<usize>,
}

impl<'a> OutputBindingTarget<'a> {
    #[inline(always)]
    pub fn from_entity<Schema, Entity>(
        target: &'a WorthQueryApplicationEffectEntity<Schema, Entity>,
    ) -> Self {
        Self {
            reference: &target.reference,
            entity: &target.entity,
            program: &target.program,
            created_effect: target.created_effect,
        }
    }

    pub const fn created_effect(&self) -> Option<usize> {
        self.created_effect
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct CandidateOutputBinding {
    posture: WorthQueryApplicationOutputPosture,
    entity_name: String,
    entity_type: TypeId,
    entity: EntityReference,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct CandidateClosureBinding {
    entity_name: String,
    entity_type: TypeId,
    entity: EntityId,
}
impl CandidateClosureBinding {
    fn committed(self) -> CommittedOutputBinding {
        CommittedOutputBinding {
            posture: WorthQueryApplicationOutputPosture::Retire,
            entity_name: self.entity_name,
            entity_type: self.entity_type,
            entity: self.entity,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorthQueryApplicationOutputCorrespondenceCandidate {
    pub binding_type: Option<TypeId>,
    pub contract_type: Option<TypeId>,
    pub expected_roles: BTreeMap<String, ExpectedOutputBinding>,
    pub expected_families: Vec<ExpectedOutputFamily>,
    pub roles: BTreeMap<String, CandidateOutputBinding>,
    pub closure_roles: BTreeMap<String, CandidateClosureBinding>,
}

impl WorthQueryApplicationOutputCorrespondenceCandidate {
    pub fn native_publication_roles(
        &self,
    ) -> impl ExactSizeIterator<
        Item = (
            &str,
            WorthQueryApplicationOutputPosture,
            &str,
            &EntityReference,
        ),
    > + Clone {
        self.roles.iter().map(|(role, binding)| {
            (
                role.as_str(),
                binding.posture,
                binding.entity_name.as_str(),
                &binding.entity,
            )
        })
    }

    pub fn native_witness_roles(
        &self,
    ) -> impl ExactSizeIterator<Item = (&str, WorthQueryApplicationOutputPosture, &str)> + Clone
    {
        self.roles
            .iter()
            .map(|(role, binding)| (role.as_str(), binding.posture, binding.entity_name.as_str()))
    }

    pub const fn binding_type(&self) -> Option<TypeId> {
        self.binding_type
    }

    pub fn is_empty(&self) -> bool {
        self.expected_roles.is_empty() && self.expected_families.is_empty() && self.roles.is_empty()
    }

    pub fn remap_created_partition(
        mut self,
        mutation_partition: worth_relational::facade::identity::PartitionId,
    ) -> Self {
        for binding in self.roles.values_mut() {
            if let EntityReference::Created(created) = &mut binding.entity {
                created.partition_id = mutation_partition;
            }
        }
        self
    }

    /// Expect the roles and families `Contract` declares, as a binding with
    /// that output contract would. The contract stands in for the binding's
    /// own type, so the program's publication is recorded like any output.
    pub fn prepare_test_contract<Schema, Contract>(&mut self)
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
        Contract: worth_query_declaration::facade::application_operation::ApplicationMutationOutputContract<Schema>,
{
        let (roles, families) = self
            .prepare_contract::<Schema, Contract>()
            .expect("the test contract is well formed");
        self.binding_type = Some(TypeId::of::<Contract>());
        self.contract_type = Some(TypeId::of::<Contract>());
        self.expected_roles.extend(roles);
        self.expected_families.extend(families);
    }

    pub fn validate_binding<Schema, Entity>(
        &self,
        role: &OutputRoleUse,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        program: &std::sync::Arc<()>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.validate_binding_target(role, &OutputBindingTarget::from_entity(target), program)
    }

    #[doc(hidden)]
    pub fn validate_binding_target(
        &self,
        role: &OutputRoleUse,
        target: &OutputBindingTarget<'_>,
        program: &Arc<()>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let posture = role.posture;
        let name = role.name.as_str();
        validate_role_name(name)?;
        if !std::sync::Arc::ptr_eq(program, target.program) {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                name,
            ));
        }
        validate_reference_posture(posture, target.reference, name)?;
        if self
            .contract_type
            .is_some_and(|existing| existing != role.contract_type)
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignOutputRole,
                name,
            ));
        }
        let exact = self.expected_roles.get(name);
        let family = self
            .expected_families
            .iter()
            .find(|family| family_matches(name, &family.prefix));
        let (posture_allowed, expected_entity, cardinality) = match (exact, family) {
            (Some(expected), None) => (
                expected.posture == posture,
                expected.entity_name,
                expected.cardinality,
            ),
            (None, Some(expected)) => (
                expected.postures.allows(posture),
                expected.entity_name,
                ApplicationMutationOutputRoleCardinality::ExactlyOne,
            ),
            _ => {
                return Err(denial(
                    WorthQueryApplicationAttemptDenialKind::UndeclaredOutputRole,
                    name,
                ))
            }
        };
        if expected_entity != target.entity || expected_entity != role.entity_name {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::OutputRoleEntityMismatch,
                name,
            ));
        }
        if !posture_allowed {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::OutputRoleActionMismatch,
                name,
            ));
        }
        if cardinality != role.cardinality {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::OutputRoleCardinalityMismatch,
                name,
            ));
        }
        if self.roles.contains_key(name) {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::DuplicateOutputRole,
                name,
            ));
        }
        Ok(())
    }

    pub fn insert_binding<Schema, Entity>(
        &mut self,
        role: OutputRoleUse,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
    ) {
        self.insert_binding_target(role, &OutputBindingTarget::from_entity(target));
    }

    #[doc(hidden)]
    pub fn insert_binding_target(&mut self, role: OutputRoleUse, target: &OutputBindingTarget<'_>) {
        self.contract_type = Some(role.contract_type);
        self.roles.insert(
            role.name,
            CandidateOutputBinding {
                posture: role.posture,
                entity_name: target.entity.into(),
                entity_type: role.entity_type,
                entity: target.reference.clone(),
            },
        );
    }

    pub fn bind<Schema, Entity>(
        &mut self,
        role: OutputRoleUse,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        program: &std::sync::Arc<()>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.validate_binding(&role, target, program)?;
        self.insert_binding(role, target);
        Ok(())
    }
}

fn validate_reference_posture(
    posture: WorthQueryApplicationOutputPosture,
    reference: &EntityReference,
    role: &str,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let valid = matches!(
        (posture, reference),
        (
            WorthQueryApplicationOutputPosture::Create,
            EntityReference::Created(_)
        ) | (
            WorthQueryApplicationOutputPosture::Preserve,
            EntityReference::Existing(_)
        ) | (
            WorthQueryApplicationOutputPosture::Retire,
            EntityReference::Existing(_)
        )
    );
    valid.then_some(()).ok_or_else(|| {
        denial(
            WorthQueryApplicationAttemptDenialKind::OutputRoleActionMismatch,
            role,
        )
    })
}

pub fn validate_role_name(role: &str) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if WorthQueryApplicationOutputRoleNameDenial::validate(role).is_err() {
        Err(denial(
            WorthQueryApplicationAttemptDenialKind::InvalidOutputRole,
            role,
        ))
    } else {
        Ok(())
    }
}

fn family_matches(role: &str, prefix: &str) -> bool {
    role.strip_prefix(prefix)
        .is_some_and(|member| !member.is_empty())
}

fn denial(
    kind: WorthQueryApplicationAttemptDenialKind,
    subject: impl Into<String>,
) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(kind, subject)
}

mod court_doors_for_test;
