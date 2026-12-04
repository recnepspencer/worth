//! Action that transfers a dossier from its current site to a target site by
//! unlinking the old `DossierSite` edge and linking the new one in one commit.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::*, worth_query_ability, worth_query_policy, WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationAttemptDenial, WorthQueryInvariantMutationTarget as Target,
    WorthQueryOperationBodyDenial,
};

use super::schema::*;

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = TransferSchema,
    context = Desktop,
    namespace = NAMESPACE,
    member,
    input = TransferDossierSiteInput,
    operation = TransferDossierSiteOp,
    binding = TransferDossierSiteBinding,
    delivery = DossierSiteTransferred,
    result = UnitApplicationValueBinding,
    decision = TransferTargets,
    program,
    access(
        read_entities: [Dossier, Site];
        read_fields: [DossierRow::COL.dossier_id, SiteRow::COL.site_code, SiteRow::COL.active];
        read_relations: [DossierSite];
        links: [DossierSite];
        unlinks: [DossierSite];
    )
)]
pub struct TransferDossierSite {
    #[worth_query(scope = DossierRow::COL.dossier_id)]
    pub dossier: String,
    pub target_site: String,
}

worth_query_ability!(pub TransferDossier scoped_to Dossier, in TransferSchema);
worth_query_policy!(pub TransferPolicy in TransferSchema);
impl OperationRequiresAbility<TransferDossierSiteOp> for TransferDossier {}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<TransferSchema>,
) -> ApplicationSchemaDeclarationBuilder<TransferSchema> {
    let rule = ApplicationAuthorizationPathBuilder::from_principal(User::reference())
        .forward(Grantee::reference())
        .forward(GrantSite::reference())
        .when(SiteRow::COL.active.eq(true))
        .reverse(DossierSite::reference())
        .allow(Dossier::reference());
    schema
        .policy(TransferPolicy::reference())
        .ability_rule(
            TransferDossier::reference(),
            TransferPolicy::reference(),
            rule,
        )
        .operation_requires_ability(
            TransferDossierSiteOp::reference(),
            TransferDossier::reference(),
        )
}

pub struct TransferTargets {
    dossier: Target<TransferSchema, Dossier>,
    from_sites: Vec<Target<TransferSchema, Site>>,
    target_site: Target<TransferSchema, Site>,
}

pub struct TransferDossierSiteHandler;

type Reader<'a, 'b, 'c> = DecisionReader<'a, 'b, 'c, TransferSchema, TransferDossierSiteBinding>;
type Writer<'a> = CandidateWriter<'a, TransferSchema, TransferDossierSiteBinding>;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

impl OperationHandler<TransferSchema, TransferDossierSiteBinding> for TransferDossierSiteHandler {
    fn decide(
        &self,
        input: &TransferDossierSite,
        reader: &mut Reader<'_, '_, '_>,
    ) -> Result<TransferTargets, Failure> {
        let dossier = reader
            .resolve_entity(DossierRow::COL.dossier_id, input.dossier.clone())
            .map_err(HandlerFailure::Execution)?;
        let target_site = reader
            .resolve_entity(SiteRow::COL.site_code, input.target_site.clone())
            .map_err(HandlerFailure::Execution)?;
        let existing = reader
            .relations_from(DossierSite::reference(), &dossier)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))?;
        let mut from_sites = Vec::with_capacity(existing.len());
        for edge in existing {
            from_sites.push(
                reader
                    .mutation_target(edge.to())
                    .map_err(HandlerFailure::Execution)?,
            );
        }
        Ok(TransferTargets {
            dossier: reader
                .mutation_target(&dossier)
                .map_err(HandlerFailure::Execution)?,
            from_sites,
            target_site: reader
                .mutation_target(&target_site)
                .map_err(HandlerFailure::Execution)?,
        })
    }

    fn build_candidate(
        &self,
        input: &TransferDossierSite,
        decision: TransferTargets,
        writer: &mut Writer<'_>,
    ) -> Result<(), Failure> {
        apply_transfer(input, &decision, writer)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(*cause)))
    }
}

fn apply_transfer(
    input: &TransferDossierSite,
    decision: &TransferTargets,
    writer: &mut Writer<'_>,
) -> Result<(), Box<WorthQueryApplicationAttemptDenial>> {
    let dossier = writer.projected_entity(&decision.dossier)?;
    for old_site in &decision.from_sites {
        let old = writer.projected_entity(old_site)?;
        writer.unlink(DossierSite::reference(), &dossier, &old)?;
    }
    let target = writer.projected_entity(&decision.target_site)?;
    writer.link(
        DossierSite::reference(),
        format!("{}/site/{}", input.dossier, input.target_site),
        &dossier,
        &target,
    )?;
    Ok(())
}
