use super::*;

pub struct ExternalMapping;
impl fragment::Entity for ExternalMapping {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "ExternalMapping";
    type Aspects = (ExternalIdentity,);
    type Relations = (MappingTarget,);
}
impl ExternalMapping {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct Principal;
impl fragment::Entity for Principal {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Principal";
    type Aspects = (PrincipalFacts,);
    type Relations = (
        MutationGrantGrantee,
        MutationGrantGrantor,
        GrantGrantee,
        GrantGrantor,
    );
}
impl Principal {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct Registry;
impl fragment::Entity for Registry {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Registry";
    type Aspects = (RegistryFacts,);
    type Relations = (super::super::super::operation_authorization::RegistryCreator,);
}
impl Registry {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct Model;
impl fragment::Entity for Model {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Model";
    type Aspects = (ModelFacts,);
    type Relations = (
        ModelTarget,
        ModelProposal,
        ModelClaim,
        ModelResult,
        super::super::super::operation_authorization::ModelParticipant,
    );
}
impl Model {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct Target;
impl fragment::Entity for Target {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Target";
    type Aspects = (TargetFacts,);
    type Relations = ();
}
impl Target {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct Proposal;
impl fragment::Entity for Proposal {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Proposal";
    type Aspects = (ProposalFacts,);
    type Relations = ();
}
impl Proposal {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct MutationGrant;
impl fragment::Entity for MutationGrant {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "MutationGrant";
    type Aspects = (MutationGrantFacts,);
    type Relations = (MutationGrantResource, MutationGrantParent);
}
impl MutationGrant {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct AcceptanceClaim;
impl fragment::Entity for AcceptanceClaim {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "AcceptanceClaim";
    type Aspects = (ClaimFacts,);
    type Relations = ();
}
impl AcceptanceClaim {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct AcceptanceResult;
impl fragment::Entity for AcceptanceResult {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "AcceptanceResult";
    type Aspects = (ResultFacts,);
    type Relations = ();
}
impl AcceptanceResult {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
pub struct Grant;
impl fragment::Entity for Grant {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Grant";
    type Aspects = (GrantFacts,);
    type Relations = (GrantResource, GrantParent);
}
impl Grant {
    pub fn reference() -> ApplicationEntityRef<Schema, Self> {
        entity(ProposalRecords, Self)
    }
}
