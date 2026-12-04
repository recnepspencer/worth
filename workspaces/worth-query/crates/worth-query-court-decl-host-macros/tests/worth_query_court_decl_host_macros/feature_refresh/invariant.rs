//! No part may grow past what the shop can build.
use worth_query_decl::facade::application_schema::*;
use worth_query_host::facade::application_contribution::WorthQueryApplicationContributionSetup;
use worth_query_host::facade::application_invariants::{
    WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantFieldBinding, WorthQueryApplicationInvariantRule,
    WorthQueryApplicationInvariantSchemaResolver, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryApplicationInvariantVerdict, WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
};
use worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial;

use super::schema::*;

/// The largest shape the shop can build.
pub const LARGEST: u64 = 1_000;
pub const TOO_LARGE: &str = "parts.too_large";

pub struct Buildable;
impl ApplicationInvariantMarkerIdentity<PartSchema> for Buildable {
    const IDENTIFIER: &'static str = "feature-refresh-buildable";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
    let targets = || [ApplicationInvariantScopeTarget::Entity("Part".into())];
    schema.invariant(ApplicationInvariantDefinition::new(
        Buildable::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            targets(),
            targets(),
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    ))
}

pub fn install(
    setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let point = ApplicationInvariantExecutionPoint::CommitBoundary;
    setup.invariant(Buildable::reference(), point, resolve)
}

fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, PartSchema>,
) -> Result<Rule, String> {
    Ok(Rule {
        part: resolver.typed_entity(Part::reference()).ok_or("part")?,
        shape: resolver.typed_field(PartRow::COL.shape).ok_or("shape")?,
    })
}

pub struct Rule {
    part: WorthQueryApplicationInvariantEntityBinding<PartSchema, Part>,
    shape: WorthQueryApplicationInvariantFieldBinding<PartSchema, Part, u64>,
}

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type Touched = Vec<WorthQueryApplicationInvariantEntity<PartSchema, Part>>;

impl WorthQueryApplicationInvariantRule<PartSchema> for Rule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Touched;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, PartSchema>,
    ) -> Result<Touched, Error> {
        let proposed = planner.proposed();
        let parts = proposed.touched_entities_of(&self.part)?;
        for part in &parts {
            proposed.field(&self.shape, part)?;
        }
        Ok(parts)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, PartSchema>,
        parts: &Touched,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        for part in parts {
            let shape = context.proposed().field(&self.shape, part)?;
            if shape.unwrap_or_default() > LARGEST {
                let refusal = WorthQueryDomainRefusal::new(TOO_LARGE, "The part is too large.")
                    .expect("the reason is admissible");
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(refusal));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
