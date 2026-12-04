//! No item has less than nothing on hand.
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

pub struct NonNegativeStock;
impl ApplicationInvariantMarkerIdentity<StockSchema> for NonNegativeStock {
    const IDENTIFIER: &'static str = "branch-merge-non-negative-stock";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<StockSchema>,
) -> ApplicationSchemaDeclarationBuilder<StockSchema> {
    let targets = || [ApplicationInvariantScopeTarget::Entity("Item".into())];
    schema.invariant(ApplicationInvariantDefinition::new(
        NonNegativeStock::reference(),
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
    setup: &mut WorthQueryApplicationContributionSetup<'_, StockSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.invariant(
        NonNegativeStock::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        resolve,
    )
}

fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, StockSchema>,
) -> Result<Rule, String> {
    Ok(Rule {
        item: resolver.typed_entity(Item::reference()).ok_or("item")?,
        on_hand: resolver
            .typed_field(ItemRow::COL.on_hand)
            .ok_or("on hand")?,
    })
}

pub struct Rule {
    item: WorthQueryApplicationInvariantEntityBinding<StockSchema, Item>,
    on_hand: WorthQueryApplicationInvariantFieldBinding<StockSchema, Item, i64>,
}

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type Touched = Vec<WorthQueryApplicationInvariantEntity<StockSchema, Item>>;

impl WorthQueryApplicationInvariantRule<StockSchema> for Rule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Touched;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, StockSchema>,
    ) -> Result<Touched, Error> {
        let proposed = planner.proposed();
        let items = proposed.touched_entities_of(&self.item)?;
        for item in &items {
            proposed.field(&self.on_hand, item)?;
        }
        Ok(items)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, StockSchema>,
        items: &Touched,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        let proposed = context.proposed();
        for item in items {
            if proposed.field(&self.on_hand, item)?.unwrap_or_default() < 0 {
                let refusal =
                    WorthQueryDomainRefusal::new("stock.negative", "An item has no such stock.")
                        .expect("the stock reason is admissible");
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(refusal));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
