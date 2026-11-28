use super::*;

#[derive(Default)]
pub struct IntentProjector(pub Option<domain::WorthQueryTemporalCondition>);

impl
    domain::WorthQueryTemporalIntentProjector<
        TemporalReadyNode,
        CourtroomClock,
        IntentQueryResult,
        TemporalInput,
    > for IntentProjector
{
    const SEMANTIC_IDENTITY: &'static str = "worth.query.host.courtroom.projector";

    fn project(
        &self,
        row: &IntentQueryResult,
    ) -> Result<
        domain::WorthQueryTemporalIntentCandidate<CourtroomClock, TemporalInput>,
        domain::WorthQueryTemporalIntentProjectionFailure,
    > {
        let identity = domain::WorthQueryTemporalIntentIdentity::declare(row.identity.clone())
            .map_err(projection_failure)?;
        let input_identity =
            domain::WorthQueryTemporalOperationInputIdentity::declare(row.input.clone())
                .map_err(projection_failure)?;
        // Every part that makes the wake the same intent goes into the relation.
        // Inputs prefixed with `"shared:"` intentionally collide host relations
        // across distinct intents to exercise pre-invocation intent-drift fencing.
        let idempotency = if row.input.starts_with("shared:") {
            domain::WorthQueryTemporalIntentIdempotencyRelation::declare(&"shared-relation")
        } else {
            domain::WorthQueryTemporalIntentIdempotencyRelation::declare(&(
                &row.identity,
                row.revision,
                &row.input,
            ))
        }
        .map_err(|denial| projection_failure(format!("{denial:?}")))?;
        let due = domain::WorthQueryClockCoordinate::from_nanoseconds(row.due);
        let input = TemporalInput(row.input.clone());
        let candidate = match row.lifecycle.as_str() {
            "active" => domain::WorthQueryTemporalIntentCandidate::active::<
                worth_query_host::facade::declaration::application_schema::StringApplicationValueBinding,
            >(
                identity,
                row.identity.clone(),
                row.revision,
                due,
                input,
                input_identity,
                idempotency,
            ),
            "cancelled" => domain::WorthQueryTemporalIntentCandidate::cancelled::<
                worth_query_host::facade::declaration::application_schema::StringApplicationValueBinding,
            >(
                identity,
                row.identity.clone(),
                row.revision,
                due,
                input,
                input_identity,
                idempotency,
            ),
            _ => domain::WorthQueryTemporalIntentCandidate::completed::<
                worth_query_host::facade::declaration::application_schema::StringApplicationValueBinding,
            >(
                identity,
                row.identity.clone(),
                row.revision,
                due,
                input,
                input_identity,
                idempotency,
            ),
        }
        .map_err(|_| projection_failure("intent record identity must encode"))?;
        Ok(match self.0 {
            Some(condition) => candidate.with_temporal_condition(condition),
            None => candidate,
        })
    }
}

pub fn projection_failure(
    detail: impl Into<String>,
) -> domain::WorthQueryTemporalIntentProjectionFailure {
    domain::WorthQueryTemporalIntentProjectionFailure::new(
        domain::WorthQueryTemporalIntentProjectionFailureKind::InvalidIdentity,
        detail,
    )
}
