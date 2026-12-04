use super::*;

mod recovery_refresh_observation;

/// Every route creating a successor preserves exact-publication recovery.
pub fn permit_refresh(
    kind: crate::domain_computation::primary_graph::application_output_demand::DemandAdmissionKind,
    subject: &'static str,
) -> Result<(), WorthQueryOutputDemandDenial> {
    use crate::domain_computation::primary_graph::application_output_demand::DemandAdmissionKind;
    if kind == DemandAdmissionKind::Recovery {
        return Err(denial(
            WorthQueryOutputDemandDenialKind::Superseded,
            subject,
        ));
    }
    Ok(())
}

mod coordination;
