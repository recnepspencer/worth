//! Rooted capability contracts over `Site` and `Dossier` reached through
//! `GrantSite -> Site <- DossierSite <- Dossier`.
use worth_query_decl::facade::application_capability::*;
use worth_query_decl::facade::application_schema::{fragment::RecordSelection, *};
use worth_query_decl::facade::{
    worth_query_capability, worth_query_capability_context,
    worth_query_capability_context_entity_slot, worth_query_capability_provenance,
};

use super::schema::*;

pub const PUBLISH: &str = "publish";
pub const ENROLL: &str = "enroll";
pub const START: &str = "start";
pub const PROPOSE: &str = "propose";
pub const ADVANCE: &str = "advance";
pub const READ_SUBJECT: &str = "read-subject";
pub const READ_DEFINITION: &str = "read-definition";
pub const PURPOSE: &str = "dossier-workflow";
pub const ACTIVE: &str = "active";

worth_query_capability_context!(pub SiteWorkflowContext in TransferSchema);
worth_query_capability_provenance!(pub SiteWorkflowProvenance in TransferSchema);
worth_query_capability_context_entity_slot!(pub SubjectSite in TransferSchema, SiteWorkflowContext => Site);
worth_query_capability!(pub PublishCapability in TransferSchema);
worth_query_capability!(pub EnrollCapability in TransferSchema);

pub type SiteProjection =
    ApplicationCapabilityRequestProjection<TransferSchema, Site, SiteWorkflowContext>;

pub fn encoded(value: &str) -> ApplicationEncodedScalarValue<StringApplicationValueBinding> {
    ApplicationEncodedScalarValue::try_new(value.to_owned()).expect("grant text encodes")
}

pub fn site_request(
    site: &str,
    action: &str,
) -> Result<SiteProjection, ApplicationCapabilityRequestProjectionDenial> {
    let selector = ApplicationCapabilityEntitySelector::new(SiteRow::COL.site_code, encoded(site))
        .map_err(|_| ApplicationCapabilityRequestProjectionDenial::input_variant("site"))?;
    Ok(ApplicationCapabilityRequestProjection::new(
        selector,
        encoded(action),
        encoded(PURPOSE),
        ApplicationCapabilityRequestContext::new(SiteWorkflowContext::reference()),
    ))
}

pub fn field(field: impl RecordSelection) -> ApplicationCapabilityFieldBinding {
    ApplicationCapabilityFieldBinding::from_reference(field).expect("grant field binds")
}

fn value(
    field: impl RecordSelection<Value = String, Binding = StringApplicationValueBinding> + 'static,
    accepted: &str,
) -> ApplicationCapabilityValueBinding {
    ApplicationCapabilityValueBinding::new(field, encoded(accepted)).expect("grant value binds")
}

fn active_site() -> ApplicationCapabilityValueBinding {
    ApplicationCapabilityValueBinding::new(
        SiteRow::COL.active,
        ApplicationEncodedScalarValue::<BoolApplicationValueBinding>::try_new(true)
            .expect("bool encodes"),
    )
    .expect("active binding")
}

fn composition(allow: ApplicationCapabilityGraphClause) -> ApplicationCapabilityComposition {
    ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([allow])),
            ApplicationCapabilityDenyRule::not_applicable(),
            ApplicationCapabilityConflictRule::not_applicable(),
        ),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
            ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::forbidden(),
            ApplicationCapabilityDisclosureRule::not_applicable(),
        ),
    )
}

pub fn site_contract<Cap, Op, Input>(
    capability: ApplicationCapabilityRef<TransferSchema, Cap>,
    operation: ApplicationOperationRef<TransferSchema, Op, Input>,
    action: &str,
) -> ApplicationCapabilityContract<TransferSchema, Cap, Op, Input>
where
    Cap: ApplicationCapabilityMarkerIdentity<Schema = TransferSchema> + 'static,
    Op: ApplicationOperationMarkerIdentity<TransferSchema> + 'static,
    Op::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    Input: ApplicationCapabilityRequest<TransferSchema, Cap> + 'static,
{
    let allow = ApplicationCapabilityGraphClause::new(
        ApplicationAuthorizationPathBuilder::from_principal(User::reference())
            .forward(Grantee::reference())
            .forward(GrantSite::reference())
            .allow(Site::reference()),
    );
    let resource = ApplicationCapabilityRelationBinding::from_reference(GrantSite::reference());
    build_contract(capability, operation, action, allow, resource)
}

pub fn dossier_contract<Cap, Op, Input>(
    capability: ApplicationCapabilityRef<TransferSchema, Cap>,
    operation: ApplicationOperationRef<TransferSchema, Op, Input>,
    action: &str,
) -> ApplicationCapabilityContract<TransferSchema, Cap, Op, Input>
where
    Cap: ApplicationCapabilityMarkerIdentity<Schema = TransferSchema> + 'static,
    Op: ApplicationOperationMarkerIdentity<TransferSchema> + 'static,
    Op::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    Input: ApplicationCapabilityRequest<TransferSchema, Cap> + 'static,
{
    let path = ApplicationAuthorizationPathBuilder::from_principal(User::reference())
        .forward(Grantee::reference())
        .forward(GrantSite::reference())
        .reverse(DossierSite::reference())
        .allow(Dossier::reference());
    let allow = ApplicationCapabilityGraphClause::new(path).anchored([
        ApplicationCapabilityPathContextAnchor::after_forward(
            GrantSite::reference(),
            SubjectSite::reference(),
        ),
    ]);
    let resource =
        ApplicationCapabilityResourcePath::root(GrantSite::reference(), SubjectSite::reference())
            .reverse(DossierSite::reference())
            .finish()
            .expect("dossier resource path is finite");
    build_contract(capability, operation, action, allow, resource)
}

fn build_contract<Cap, Op, Input>(
    capability: ApplicationCapabilityRef<TransferSchema, Cap>,
    operation: ApplicationOperationRef<TransferSchema, Op, Input>,
    action: &str,
    allow: ApplicationCapabilityGraphClause,
    resource: impl Into<ApplicationCapabilityResourcePath>,
) -> ApplicationCapabilityContract<TransferSchema, Cap, Op, Input>
where
    Cap: ApplicationCapabilityMarkerIdentity<Schema = TransferSchema> + 'static,
    Op: ApplicationOperationMarkerIdentity<TransferSchema> + 'static,
    Op::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    Input: ApplicationCapabilityRequest<TransferSchema, Cap> + 'static,
{
    ApplicationCapabilityContractBuilder::new(capability, operation, Grant::reference())
        .target(ApplicationCapabilityTargetDefinition::new(
            value(GrantRow::COL.action, action),
            resource,
            ApplicationCapabilityRelationDimension::not_applicable(),
            ApplicationCapabilityFieldDimension::not_applicable(),
            value(GrantRow::COL.purpose, PURPOSE),
        ))
        .constraints(ApplicationCapabilityConstraintDefinition::new(
            ApplicationCapabilityMagnitudeDimension::not_applicable(),
            ApplicationCapabilityCardinalityDimension::One,
            ApplicationCapabilityCurrentnessDefinition::standing(
                value(GrantRow::COL.status, ACTIVE),
                ApplicationCapabilityValidityDefinition::new(
                    ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                    field(GrantRow::COL.not_before),
                    field(GrantRow::COL.not_after),
                ),
            )
            .require_active(active_site()),
            SiteWorkflowContext::reference(),
        ))
        .delegation(ApplicationCapabilityDelegationDefinition::standing(
            ApplicationCapabilityRelationBinding::from_reference(Grantee::reference()),
            SiteWorkflowProvenance::reference(),
        ))
        .composition(composition(allow))
        .elevation(ApplicationCapabilityElevationRule::not_applicable())
        .build()
}
