//! Preserve each lowered mutation and its independent receipt evidence.
use super::*;

pub(super) fn materialize_commit_projections(
    lowered: Vec<WorthQueryLoweredProviderEffect>,
) -> Result<
    (
        Vec<MutationIntent>,
        Vec<WorthQueryApplicationEmission>,
        WorthQueryExpectedEffectSteps,
    ),
    WorthQueryApplicationAttemptDenial,
> {
    let mut intents = Vec::new();
    let mut emissions = Vec::new();
    let expected_steps = WorthQueryExpectedEffectSteps::from_step_groups(
        lowered.into_iter().filter_map(|effect| match effect {
            WorthQueryLoweredProviderEffect::Mutation { intent, steps } => {
                intents.push(intent);
                Some(steps)
            }
            WorthQueryLoweredProviderEffect::Emission(emission) => {
                emissions.push(emission);
                None
            }
        }),
    )?;
    Ok((intents, emissions, expected_steps))
}
