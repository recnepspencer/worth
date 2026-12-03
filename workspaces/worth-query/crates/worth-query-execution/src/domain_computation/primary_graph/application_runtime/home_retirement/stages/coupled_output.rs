//! Preserve the denial from flushing coupled outputs during Home retirement.
use super::WorthQueryHomeRetirementDenial;
use super::WorthQueryHomeRetirementOwner;

pub(super) fn coupled_output_retirement_denial(
    denial: crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial,
    consult: impl FnOnce() -> Result<(), worth_execution::WorkCeilingDenial>,
) -> WorthQueryHomeRetirementDenial {
    use crate::domain_computation::primary_graph::{
        WorthQueryOutputDemandDenialKind, WorthQueryOutputDemandRecoveryPosture,
    };
    if matches!(
        denial.kind(),
        WorthQueryOutputDemandDenialKind::ObligationPublication(_)
    ) && denial.recovery_posture() == WorthQueryOutputDemandRecoveryPosture::Terminal
    {
        return WorthQueryHomeRetirementDenial::CoupledOutputRetention(denial);
    }
    consult()
        .map_err(WorthQueryHomeRetirementDenial::Execution)
        .err()
        .unwrap_or(WorthQueryHomeRetirementDenial::Busy(
            WorthQueryHomeRetirementOwner::InstalledProducers,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_computation::primary_graph::{
        query_obligations::QueryObligationDenial, WorthQueryOutputDemandDenial,
        WorthQueryOutputDemandDenialKind as Kind,
    };

    #[test]
    fn malformed_obligation_frame_retains_its_terminal_cause_during_retirement() {
        let denial = WorthQueryOutputDemandDenial::new(
            Kind::ObligationPublication(QueryObligationDenial::MalformedFrame),
            "coupled output retention",
        );
        let WorthQueryHomeRetirementDenial::CoupledOutputRetention(denial) =
            coupled_output_retirement_denial(denial, || Ok(()))
        else {
            panic!("retirement must carry the publication denial");
        };
        assert!(matches!(
            denial.kind(),
            Kind::ObligationPublication(QueryObligationDenial::MalformedFrame)
        ));
        assert_eq!(denial.subject(), "coupled output retention");
    }
}
