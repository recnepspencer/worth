//! No item's movements sum below nothing. The rule reads the declared sum of an
//! item's movements at every commit and every merge, as a bank's balance rule
//! reads the sum of an account's postings.
use std::cell::RefCell;

use worth_query_decl::facade::application_schema::*;
use worth_query_host::facade::application_contribution::WorthQueryApplicationContributionSetup;
use worth_query_host::facade::application_invariants::{
    WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantIncomingSumBinding, WorthQueryApplicationInvariantRule,
    WorthQueryApplicationInvariantSchemaResolver, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryApplicationInvariantVerdict, WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
    WorthQueryInvariantProjectionWork,
};
use worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial;

use super::schema::*;

pub struct ItemLedger;
impl ApplicationInvariantMarkerIdentity<StockSchema> for ItemLedger {
    const IDENTIFIER: &'static str = "branch-merge-item-ledger";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<StockSchema>,
) -> ApplicationSchemaDeclarationBuilder<StockSchema> {
    let targets = || {
        [
            ApplicationInvariantScopeTarget::Entity("Item".into()),
            ApplicationInvariantScopeTarget::Entity("Movement".into()),
            ApplicationInvariantScopeTarget::Relation("Moves".into()),
        ]
    };
    schema.invariant(ApplicationInvariantDefinition::new(
        ItemLedger::reference(),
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
        ItemLedger::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        resolve,
    )
}

fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, StockSchema>,
) -> Result<Rule, String> {
    Ok(Rule {
        item: resolver.typed_entity(Item::reference()).ok_or("item")?,
        stock: resolver
            .typed_incoming_sum(Moves::reference(), MovementRow::COL.quantity)
            .ok_or("an item's movements")?,
    })
}

thread_local! {
    /// What each evaluation on this thread read, for courts of its cost.
    static EVALUATIONS: RefCell<Vec<WorthQueryInvariantProjectionWork>> =
        const { RefCell::new(Vec::new()) };
}

/// What each evaluation on this thread read since the last call.
pub fn evaluations() -> Vec<WorthQueryInvariantProjectionWork> {
    EVALUATIONS.with(|reads| reads.take())
}

#[derive(Default)]
pub(crate) struct AggregateSamples {
    pub allocations: usize,
    pub bytes: usize,
    pub sums: Vec<(i64, u64)>,
}

thread_local! {
    static AGGREGATE_SAMPLES: RefCell<Option<AggregateSamples>> = const { RefCell::new(None) };
}

pub(crate) fn measure_aggregate_reads(body: impl FnOnce()) -> AggregateSamples {
    AGGREGATE_SAMPLES.with(|slot| *slot.borrow_mut() = Some(AggregateSamples::default()));
    body();
    AGGREGATE_SAMPLES.with(|slot| slot.take().unwrap())
}

fn observe_aggregate(
    read: impl FnOnce() -> Result<
        worth_query_host::facade::application_invariants::WorthQueryInvariantAggregate<i64>,
        worth_query_host::facade::application_invariants::WorthQueryInvariantAccessDenial,
    >,
) -> Result<
    worth_query_host::facade::application_invariants::WorthQueryInvariantAggregate<i64>,
    worth_query_host::facade::application_invariants::WorthQueryInvariantAccessDenial,
> {
    if AGGREGATE_SAMPLES.with(|slot| slot.borrow().is_none()) {
        return read();
    }
    let mut output = None;
    let (allocations, bytes) = crate::cost::measure(|| output = Some(read()));
    let output = output.unwrap();
    AGGREGATE_SAMPLES.with(|slot| {
        let mut slot = slot.borrow_mut();
        let sample = slot.as_mut().unwrap();
        sample.allocations += allocations;
        sample.bytes += bytes;
        if let Ok(value) = &output {
            sample.sums.push((*value.value(), value.source_count()));
        }
    });
    output
}

pub struct Rule {
    item: WorthQueryApplicationInvariantEntityBinding<StockSchema, Item>,
    stock:
        WorthQueryApplicationInvariantIncomingSumBinding<StockSchema, Moves, Movement, Item, i64>,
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
            observe_aggregate(|| proposed.summarize_exclusive_incoming(&self.stock, item))?;
        }
        Ok(items)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, StockSchema>,
        items: &Touched,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        let proposed = context.proposed();
        let mut overdrawn = false;
        for item in items {
            let stock =
                observe_aggregate(|| proposed.summarize_exclusive_incoming(&self.stock, item))?;
            overdrawn |= *stock.value() < 0;
        }
        EVALUATIONS.with(|reads| reads.borrow_mut().push(context.reads()));
        if !overdrawn {
            return Ok(WorthQueryApplicationInvariantVerdict::Pass);
        }
        let refusal = WorthQueryDomainRefusal::new(
            "stock.overdrawn",
            "An item's movements take out more than was put in.",
        )
        .expect("the ledger reason is admissible");
        Ok(WorthQueryApplicationInvariantVerdict::Violation(refusal))
    }
}
