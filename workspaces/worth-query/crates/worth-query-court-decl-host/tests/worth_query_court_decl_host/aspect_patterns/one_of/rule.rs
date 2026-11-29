use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
#[derive(Clone, Debug, PartialEq, Eq, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum Refusal {
    Membership {
        subject: String,
        present: u64,
    },
    Capacity {
        field: String,
        maximum: u64,
        observed: u64,
    },
}
worth_query_value_binding!(pub RefusalBinding for Refusal { identity: "native-record-patterns.refusal.v1", scalar: String, canonical: ValueDecodeBounds::new(256, 64, 8, 8), });
pub struct OneOf;
impl ApplicationInvariantMarkerIdentity<Schema> for OneOf {
    const IDENTIFIER: &'static str = "native-record-one-of";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}
pub fn definition() -> ApplicationInvariantDefinition<Schema, OneOf> {
    ApplicationInvariantDefinition::new(
        OneOf::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            [ApplicationInvariantScopeTarget::Entity("Record".into())],
            [ApplicationInvariantScopeTarget::Entity("Record".into())],
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}
type Field = WorthQueryApplicationInvariantFieldBinding<Schema, Record, u64>;
pub struct Rule {
    key: WorthQueryApplicationInvariantFieldBinding<Schema, Record, String>,
    first: Field,
    second: Field,
    required: Field,
    third: Field,
}
pub fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, Schema>,
) -> Result<Rule, String> {
    Ok(Rule {
        key: resolver
            .typed_field(select_field::<_, _, _, String, _, _>(
                PatternModel,
                Record,
                Identity,
                "Key",
            ))
            .ok_or("key")?,
        first: resolver
            .typed_field(select_field::<_, _, _, u64, _, _>(
                PatternModel,
                Record,
                First,
                "FirstValue",
            ))
            .ok_or("first")?,
        second: resolver
            .typed_field(select_field::<_, _, _, u64, _, _>(
                PatternModel,
                Record,
                Second,
                "SecondValue",
            ))
            .ok_or("second")?,
        required: resolver
            .typed_field(select_field::<_, _, _, u64, _, _>(
                PatternModel,
                Record,
                Second,
                "SecondRequired",
            ))
            .ok_or("required")?,
        third: resolver
            .typed_field(select_field::<_, _, _, u64, _, _>(
                PatternModel,
                Record,
                Third,
                "ThirdValue",
            ))
            .ok_or("third")?,
    })
}
impl WorthQueryApplicationInvariantRule<Schema> for Rule {
    type Refusal = Refusal;
    type RefusalBinding = RefusalBinding;
    type Scope = Vec<WorthQueryApplicationInvariantEntity<Schema, Record>>;
    const USES_LEASE_BUDGET: bool = true;
    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, Schema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError<Refusal>> {
        let budget = planner.lease_budget();
        self.prepare(planner, budget)
    }
    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, Schema>,
        scope: &Self::Scope,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<Refusal>,
        WorthQueryApplicationInvariantError<Refusal>,
    > {
        let budget = context.lease_budget();
        self.check(context, scope, budget)
    }
}
impl Rule {
    fn fields(&self) -> [&Field; 4] {
        [&self.first, &self.second, &self.required, &self.third]
    }
    fn prepare(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, Schema>,
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Result<
        Vec<WorthQueryApplicationInvariantEntity<Schema, Record>>,
        WorthQueryApplicationInvariantError<Refusal>,
    > {
        let stop = || WorthQueryApplicationInvariantError::Stopped;
        if !budget.checkpoint(1) {
            return Err(stop());
        }
        let proposed = planner.proposed();
        let mut roots: Vec<WorthQueryApplicationInvariantEntity<Schema, Record>> = Vec::new();
        for field in self.fields() {
            if !budget.checkpoint(1) {
                return Err(stop());
            }
            for root in proposed
                .touched_entities(field)
                .map_err(WorthQueryApplicationInvariantError::from)?
            {
                if !budget.checkpoint(1) {
                    return Err(stop());
                }
                if !roots
                    .iter()
                    .any(|existing| existing.entity_id() == root.entity_id())
                {
                    if !budget.claim_result(std::mem::size_of_val(&root) as u64) {
                        return Err(stop());
                    }
                    roots
                        .try_reserve_exact(1)
                        .map_err(WorthQueryApplicationInvariantError::from)?;
                    roots.push(root);
                }
            }
        }
        for root in &roots {
            if !budget.checkpoint(1) {
                return Err(stop());
            }
            proposed
                .field(&self.key, root)
                .map_err(WorthQueryApplicationInvariantError::from)?;
            for field in self.fields() {
                if !budget.checkpoint(1) {
                    return Err(stop());
                }
                proposed
                    .field(field, root)
                    .map_err(WorthQueryApplicationInvariantError::from)?;
            }
        }
        Ok(roots)
    }
    fn check(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, Schema>,
        scope: &[WorthQueryApplicationInvariantEntity<Schema, Record>],
        budget: &dyn CustomInvariantLeaseBudget,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<Refusal>,
        WorthQueryApplicationInvariantError<Refusal>,
    > {
        let stop = || WorthQueryApplicationInvariantError::Stopped;
        if !budget.checkpoint(1) {
            return Err(stop());
        }
        for root in scope {
            if !budget.checkpoint(1) {
                return Err(stop());
            }
            let proposed = context.proposed();
            let mut values = [None; 4];
            for (value, field) in values.iter_mut().zip(self.fields()) {
                if !budget.checkpoint(1) {
                    return Err(stop());
                }
                *value = proposed
                    .field(field, root)
                    .map_err(WorthQueryApplicationInvariantError::from)?;
            }
            if let Some(observed) = values[0]
                && observed > 255
            {
                return Err(WorthQueryApplicationInvariantError::Cause(
                    Refusal::Capacity {
                        field: "Record.First.FirstValue".into(),
                        maximum: 255,
                        observed,
                    },
                ));
            }
            let valid = matches!(
                values,
                [Some(_), None, None, None]
                    | [None, Some(_), Some(_), None]
                    | [None, None, None, Some(_)]
            );
            if !valid {
                if !budget.checkpoint(1) {
                    return Err(stop());
                }
                let subject = proposed
                    .field(&self.key, root)
                    .map_err(WorthQueryApplicationInvariantError::from)?
                    .ok_or_else(
                        || WorthQueryApplicationInvariantError::MissingRequiredField {
                            field: "missing subject key",
                        },
                    )?;
                let present = [values[0], values[1], values[3]]
                    .into_iter()
                    .filter(Option::is_some)
                    .count() as u64;
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(
                    Refusal::Membership { subject, present },
                ));
            }
            let invalid = |_| {
                WorthQueryInvariantAccessDenial::new(
                    WorthQueryInvariantAccessDenialKind::InvalidValue,
                    "installed record pattern",
                )
            };
            let fragment = proposed.fragment(PatternModel).map_err(invalid)?;
            let mut work = |_, _| Ok(());
            let row = fragment.one_of(root, Meaning, &mut work).map_err(invalid)?;
            let observed = match row {
                MeaningRow::First(row) => [Some(row.first_value), None, None, None],
                MeaningRow::Second(row) => [
                    None,
                    Some(row.second_value),
                    Some(row.second_required),
                    None,
                ],
                MeaningRow::Third(row) => [None, None, None, Some(row.third_value)],
            };
            assert_eq!(observed, values);
            let identity = fragment
                .record(root, Identity, &mut work)
                .map_err(invalid)?;
            assert_eq!(Some(identity.key), proposed.field(&self.key, root)?);
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
