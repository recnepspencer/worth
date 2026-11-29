//! A touched-record rule exercises proposed content independently of Source scope.
use super::super::*;
use std::sync::{atomic::Ordering, Arc};
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::application_invariants::*;
pub struct CheckContent;
impl ApplicationInvariantMarkerIdentity<Schema> for CheckContent {
    const IDENTIFIER: &'static str = "ObserveReaderContent";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}
pub fn definition() -> ApplicationInvariantDefinition<Schema, CheckContent> {
    let closure = [ApplicationInvariantScopeTarget::Entity("Record".into())];
    ApplicationInvariantDefinition::new(
        CheckContent::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            closure.clone(),
            closure,
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}
pub struct Rule {
    entity: WorthQueryApplicationInvariantEntityBinding<Schema, Record>,
    key: WorthQueryApplicationInvariantFieldBinding<Schema, Record, String>,
    calls: Arc<source::Calls>,
}
pub fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, Schema>,
    calls: Arc<source::Calls>,
) -> Result<Rule, String> {
    Ok(Rule {
        entity: resolver
            .typed_entity(Record::reference())
            .ok_or("missing content record")?,
        key: resolver
            .typed_field(select_field::<_, _, _, String, _, _>(
                ContentModel,
                Record,
                crate::content_door::Identity,
                "Key",
            ))
            .ok_or("missing key")?,
        calls,
    })
}
impl WorthQueryApplicationInvariantRule<Schema> for Rule {
    type Scope = Vec<WorthQueryApplicationInvariantEntity<Schema, Record>>;
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;
    const USES_LEASE_BUDGET: bool = true;
    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, Schema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError> {
        let budget = planner.lease_budget();
        if budget.checkpoint(1) {
            (|| {
                planner
                    .proposed()
                    .touched_entities_of(&self.entity)
                    .map_err(Into::into)
            })()
        } else {
            Err(WorthQueryApplicationInvariantError::Stopped)
        }
    }
    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, Schema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        let budget = context.lease_budget();
        if !budget.checkpoint(1) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        let view = context.proposed();
        for entity in scope {
            if self.calls.scalar_decode_refusal.load(Ordering::SeqCst) != 0 {
                let swallowed = schema::refuse_during(|| {
                    let result = view.field(&self.key, entity);
                    assert!(matches!(
                        result.as_ref().err().map(|denial| denial.kind()),
                        Some(WorthQueryInvariantAccessDenialKind::InvalidValue),
                    ));
                    result.ok().flatten()
                });
                assert!(swallowed.is_none());
                if self.calls.scalar_decode_refusal.load(Ordering::SeqCst) == 2 {
                    return Err(WorthQueryApplicationInvariantError::Cause(()));
                }
                return Ok(WorthQueryApplicationInvariantVerdict::Pass);
            }

            if self.calls.reader_impostor.load(Ordering::SeqCst) != 0 {
                assert!(matches!(
                    view.content(
                        entity,
                        content_field(
                            select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                                ContentModel,
                                Record,
                                Samples,
                                "Values"
                            ),
                            codec::Impostor
                        )
                    ),
                    Err(ContentReadDenial::BindingContractMismatch)
                ));
                return Ok(WorthQueryApplicationInvariantVerdict::Pass);
            }
            if let Some(content) = view.content(entity, samples())? {
                if !budget.claim_result(content.payload().len() as u64) {
                    return Err(WorthQueryApplicationInvariantError::Stopped);
                }
                self.calls
                    .reader_bytes
                    .lock()
                    .unwrap()
                    .push(content.payload().to_vec());
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
