use worth_query_installation::facade::{
    InstalledAftermathPostcondition, InstalledCorrectionMechanism, PublishedAftermathPosture,
    WorthQueryInstalledAftermathContract,
};

pub fn reversal_posture(contract: Option<&WorthQueryInstalledAftermathContract>) -> String {
    let Some(contract) = contract else {
        return "none".to_owned();
    };
    match (contract.published_posture(), contract.mechanism()) {
        (PublishedAftermathPosture::Irreversible, _) => "irreversible".to_owned(),
        (
            PublishedAftermathPosture::Compensatable,
            Some(InstalledCorrectionMechanism::Compensation(compensation)),
        ) => format!(
            "compensation:{}:{}",
            compensation.compensating_operation_slot(),
            aftermath_postcondition(compensation.postcondition())
        ),
        (PublishedAftermathPosture::Reconcilable, mechanism) => match mechanism {
            Some(InstalledCorrectionMechanism::Compensation(compensation)) => format!(
                "reconcilable-compensation:{}:{}",
                compensation.compensating_operation_slot(),
                aftermath_postcondition(compensation.postcondition())
            ),
            None => "reconcilable".to_owned(),
        },
        _ => "declaration-incomplete".to_owned(),
    }
}

fn aftermath_postcondition(postcondition: &InstalledAftermathPostcondition) -> String {
    match postcondition {
        InstalledAftermathPostcondition::ExactPriorTruth => "exact-prior-truth".to_owned(),
        InstalledAftermathPostcondition::InvariantRestored { invariant } => {
            format!("invariant-restored:{invariant}")
        }
        InstalledAftermathPostcondition::BusinessPostcondition { identity } => {
            format!("business-postcondition:{identity}")
        }
    }
}
