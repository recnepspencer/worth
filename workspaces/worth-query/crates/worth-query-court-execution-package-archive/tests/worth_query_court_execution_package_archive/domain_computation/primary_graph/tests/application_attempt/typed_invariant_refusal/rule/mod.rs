use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantError;
use crate::domain_computation::primary_graph::tests::application_attempt::typed_invariant_refusal::schema::Account;
use crate::domain_computation::primary_graph::tests::application_attempt::typed_invariant_refusal::schema::AccountOwner;
use crate::domain_computation::primary_graph::tests::application_attempt::typed_invariant_refusal::schema::Principal;
use crate::domain_computation::primary_graph::tests::application_attempt::typed_invariant_refusal::schema::RefusalSchema;
use worth_relational::facade::runtime::CustomInvariantLeaseBudget;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantContext;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantEntity;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantFieldBinding;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantRelationBinding;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantRule;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantSchemaResolver;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantScopePlanner;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantVerdict;
use worth_query_execution::facade::application_invariants::WorthQueryInvariantProjectionWork;
use std::sync::Arc;
use std::sync::Mutex;
use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
use worth_query_declaration::facade::application_schema::*;

#[derive(Clone, Debug, Eq, PartialEq, worth_foundational::facade::WorthValue)]
pub struct Refusal {
    pub rule: u64,
    pub observed: String,
}
worth_query_declaration::worth_query_value_binding!(pub RefusalBinding for Refusal {
    identity: "tests.account-refusal.v1", scalar: String,
    canonical: ValueDecodeBounds::new(128, 128, 4, 4),
});
worth_query_declaration::worth_query_value_binding!(pub(super) OtherBinding for Refusal {
    identity: "tests.other-refusal.v1", scalar: String,
    canonical: ValueDecodeBounds::new(128, 128, 4, 4),
});

pub struct First;
pub struct Second;
impl ApplicationInvariantMarkerIdentity<RefusalSchema> for First {
    const IDENTIFIER: &'static str = "ZFirstInstalled";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}
impl ApplicationInvariantMarkerIdentity<RefusalSchema> for Second {
    const IDENTIFIER: &'static str = "ASecondInstalled";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}
pub fn definition<I: ApplicationInvariantMarkerIdentity<RefusalSchema>>(
) -> ApplicationInvariantDefinition<RefusalSchema, I> {
    ApplicationInvariantDefinition::new(
        I::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(Some(std::num::NonZeroU64::new(1024).unwrap())),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [if I::IDENTIFIER == First::IDENTIFIER {
                ApplicationInvariantGroup::SchemaCompliance
            } else {
                ApplicationInvariantGroup::IdentityCoherence
            }],
            [
                ApplicationInvariantScopeTarget::Entity("Account".into()),
                ApplicationInvariantScopeTarget::Entity("Principal".into()),
                ApplicationInvariantScopeTarget::Relation("AccountOwner".into()),
            ],
            [
                ApplicationInvariantScopeTarget::Entity("Account".into()),
                ApplicationInvariantScopeTarget::Entity("Principal".into()),
                ApplicationInvariantScopeTarget::Relation("AccountOwner".into()),
            ],
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}

pub struct Rule {
    pub ordinal: u64,
    /// Cancels the request on finding a violation, instead of refusing.
    pub cancellation: Option<WorthQueryCancellationSource>,
    pub visits: Arc<Mutex<Vec<u64>>>,
    pub reads: Arc<Mutex<Vec<ReadSample>>>,
}
#[derive(Clone, Copy, Debug)]
pub enum ReadStage {
    Prepared,
    EvaluationStart,
    FirstView,
    SecondView,
}
#[derive(Clone, Copy, Debug)]
pub struct ReadSample {
    pub rule: u64,
    pub stage: ReadStage,
    pub reads: WorthQueryInvariantProjectionWork,
}

pub struct InstalledRule {
    pub rule: Rule,
    pub status: WorthQueryApplicationInvariantFieldBinding<RefusalSchema, Account, String>,
    pub owner: WorthQueryApplicationInvariantRelationBinding<
        RefusalSchema,
        AccountOwner,
        Principal,
        Account,
    >,
}
impl Rule {
    pub fn resolve(
        self,
        resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, RefusalSchema>,
    ) -> Result<InstalledRule, String> {
        Ok(InstalledRule {
            rule: self,
            owner: resolver
                .typed_relation(AccountOwner::reference())
                .ok_or("owner missing")?,
            status: resolver
                .typed_field(select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::application_attempt::typed_invariant_refusal::schema::RefusalSchemaRecords, Account, crate::domain_computation::primary_graph::tests::application_attempt::typed_invariant_refusal::schema::AccountPolicy, "AccountStatus"))
                .ok_or("status missing")?,
        })
    }
}
impl WorthQueryApplicationInvariantRule<RefusalSchema> for InstalledRule {
    type Scope = Vec<WorthQueryApplicationInvariantEntity<RefusalSchema, Account>>;
    type Refusal = Refusal;
    type RefusalBinding = RefusalBinding;
    const USES_LEASE_BUDGET: bool = true;
    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, RefusalSchema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError<Refusal>> {
        let budget = planner.lease_budget();
        if !budget.checkpoint(1) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        (|| {
            let proposed = planner.proposed();
            let touched = proposed
                .touched_entities(&self.status)
                .map_err(WorthQueryApplicationInvariantError::from)?;
            for entity in &touched {
                proposed
                    .field(&self.status, entity)
                    .map_err(WorthQueryApplicationInvariantError::from)?;
            }
            for entity in &touched {
                proposed
                    .relations_to(&self.owner, entity)
                    .map_err(WorthQueryApplicationInvariantError::from)?;
            }
            self.record_reads(ReadStage::Prepared, planner.reads());
            Ok(touched)
        })()
    }
    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, RefusalSchema>,
        scope: &Self::Scope,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<Refusal>,
        WorthQueryApplicationInvariantError<Refusal>,
    > {
        let budget = context.lease_budget();
        self.evaluate_under(context, scope, Some(budget))
    }
}
impl InstalledRule {
    pub fn evaluate_under(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, RefusalSchema>,
        scope: &<Self as WorthQueryApplicationInvariantRule<RefusalSchema>>::Scope,
        budget: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<Refusal>,
        WorthQueryApplicationInvariantError<Refusal>,
    > {
        self.record_reads(ReadStage::EvaluationStart, context.reads());
        for entity in scope {
            if budget.is_some_and(|b| !b.checkpoint(1)) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            self.read_status(context, entity)?;
            self.record_reads(ReadStage::FirstView, context.reads());
            let status = self.read_status(context, entity)?;
            self.record_reads(ReadStage::SecondView, context.reads());
            if status != "open" {
                self.rule.visits.lock().unwrap().push(self.rule.ordinal);
                if let Some(source) = &self.rule.cancellation {
                    source.cancel();
                    return Err(WorthQueryApplicationInvariantError::MissingRequiredField {
                        field: "evaluation cancelled",
                    });
                }
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(Refusal {
                    rule: self.rule.ordinal,
                    observed: status,
                }));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

impl InstalledRule {
    pub fn read_status(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, RefusalSchema>,
        entity: &WorthQueryApplicationInvariantEntity<RefusalSchema, Account>,
    ) -> Result<String, WorthQueryApplicationInvariantError<Refusal>> {
        let proposed = context.proposed();
        proposed
            .relations_to(&self.owner, entity)
            .map_err(WorthQueryApplicationInvariantError::from)?;
        proposed
            .field(&self.status, entity)
            .map_err(WorthQueryApplicationInvariantError::from)?
            .ok_or_else(
                || WorthQueryApplicationInvariantError::MissingRequiredField {
                    field: "status absent",
                },
            )
    }

    pub fn record_reads(&self, stage: ReadStage, reads: WorthQueryInvariantProjectionWork) {
        self.rule.reads.lock().unwrap().push(ReadSample {
            rule: self.rule.ordinal,
            stage,
            reads,
        });
    }
}
