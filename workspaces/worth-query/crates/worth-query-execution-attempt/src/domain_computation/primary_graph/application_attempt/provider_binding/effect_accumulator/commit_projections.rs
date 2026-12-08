//! Preserve each lowered mutation and its independent receipt evidence.
use super::*;

pub(super) fn materialize_commit_projections(
    lowered: impl Iterator<Item = WorthQueryLoweredProviderEffect>,
) -> Result<
    (
        WorkerIntentBatch,
        Vec<WorthQueryApplicationEmission>,
        WorthQueryExpectedEffectSteps,
    ),
    WorthQueryApplicationAttemptDenial,
> {
    let mut batch = WorkerIntentBatch::new("application-provider-attempt");
    let mut emissions = Vec::new();
    let expected_steps = WorthQueryExpectedEffectSteps::from_step_groups(lowered.filter_map(
        |effect| match effect {
            WorthQueryLoweredProviderEffect::Mutation { intent, steps } => {
                batch.intents.push(intent);
                Some(steps)
            }
            WorthQueryLoweredProviderEffect::Emission(emission) => {
                emissions.push(emission);
                None
            }
        },
    ))?;
    Ok((batch, emissions, expected_steps))
}
