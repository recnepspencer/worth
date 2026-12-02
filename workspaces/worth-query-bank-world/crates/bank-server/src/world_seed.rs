use bank_domain::estate::BankEstateWorld;
use bank_domain::model::{
    BankPrincipalId, BusinessId, EmployeeAssignmentId, EmployeeRole, InstitutionId,
};
use bank_domain::proposals::BankSnapshot;

use crate::{BankPrincipalSeed, BankProgramDeploymentGrantSeed};

pub struct BankBusinessOwnerSeed {
    business: BusinessId,
    principal: BankPrincipalId,
}

impl BankBusinessOwnerSeed {
    pub const fn new(business: BusinessId, principal: BankPrincipalId) -> Self {
        Self {
            business,
            principal,
        }
    }

    pub(crate) const fn business(&self) -> BusinessId {
        self.business
    }

    pub(crate) const fn principal(&self) -> BankPrincipalId {
        self.principal
    }
}

pub struct BankEmployeeAssignmentSeed {
    id: EmployeeAssignmentId,
    institution: InstitutionId,
    principal: BankPrincipalId,
    role: EmployeeRole,
}

impl BankEmployeeAssignmentSeed {
    pub const fn new(
        id: EmployeeAssignmentId,
        institution: InstitutionId,
        principal: BankPrincipalId,
        role: EmployeeRole,
    ) -> Self {
        Self {
            id,
            institution,
            principal,
            role,
        }
    }

    pub(crate) const fn id(&self) -> EmployeeAssignmentId {
        self.id
    }

    pub(crate) const fn institution(&self) -> InstitutionId {
        self.institution
    }

    pub(crate) const fn principal(&self) -> BankPrincipalId {
        self.principal
    }

    pub(crate) const fn role(&self) -> EmployeeRole {
        self.role
    }
}

pub struct BankWorldSeed {
    snapshot: BankSnapshot,
    principals: Vec<BankPrincipalSeed>,
    business_owners: Vec<BankBusinessOwnerSeed>,
    employees: Vec<BankEmployeeAssignmentSeed>,
    estate: Option<BankEstateWorld>,
    deployment_grants: Vec<BankProgramDeploymentGrantSeed>,
    governing_institution: Option<InstitutionId>,
    #[cfg(test)]
    pub(crate) execution_policy: Option<worth_foundational::ExecutionRequestPolicy>,
}

impl BankWorldSeed {
    pub fn new(snapshot: BankSnapshot) -> Self {
        Self {
            snapshot,
            principals: Vec::new(),
            business_owners: Vec::new(),
            employees: Vec::new(),
            estate: None,
            deployment_grants: Vec::new(),
            governing_institution: None,
            #[cfg(test)]
            execution_policy: None,
        }
    }

    /// An empty bootstrap seed for reopening an existing Directory Home.
    pub fn empty() -> Self {
        let snapshot = bank_domain::proposals::BankSnapshotBuilder::new(
            bank_domain::model::BankSnapshotVersion::new(1)
                .expect("bank snapshot version 1 is nonzero"),
        )
        .build()
        .expect("empty bank snapshot builds");
        Self::new(snapshot)
    }

    /// Explicitly binds this Home's branch and fork authority to `institution`.
    ///
    /// Required when reopening an existing single-institution Directory Home
    /// with an empty bootstrap seed; refused when the seed's snapshot contains
    /// multiple institutions or a different single institution.
    pub const fn governing_institution(mut self, institution: InstitutionId) -> Self {
        self.governing_institution = Some(institution);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_execution_policy_for_test(
        mut self,
        policy: worth_foundational::ExecutionRequestPolicy,
    ) -> Self {
        self.execution_policy = Some(policy);
        self
    }

    /// Issues only the explicitly supplied deployment permission at bootstrap.
    pub fn program_deployment_grant(mut self, grant: BankProgramDeploymentGrantSeed) -> Self {
        self.deployment_grants.push(grant);
        self
    }

    pub fn principal(mut self, principal: BankPrincipalSeed) -> Self {
        self.principals.push(principal);
        self
    }

    pub fn business_owner(mut self, owner: BankBusinessOwnerSeed) -> Self {
        self.business_owners.push(owner);
        self
    }

    pub fn employee(mut self, employee: BankEmployeeAssignmentSeed) -> Self {
        self.employees.push(employee);
        self
    }

    pub fn estate(mut self, estate: BankEstateWorld) -> Self {
        self.estate = Some(estate);
        self
    }

    pub(crate) const fn governing_institution_override(&self) -> Option<InstitutionId> {
        self.governing_institution
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        BankSnapshot,
        Vec<BankPrincipalSeed>,
        Vec<BankBusinessOwnerSeed>,
        Vec<BankEmployeeAssignmentSeed>,
        Option<BankEstateWorld>,
        Vec<BankProgramDeploymentGrantSeed>,
    ) {
        (
            self.snapshot,
            self.principals,
            self.business_owners,
            self.employees,
            self.estate,
            self.deployment_grants,
        )
    }
}
