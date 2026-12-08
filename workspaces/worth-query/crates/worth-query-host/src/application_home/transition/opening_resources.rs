use worth_relational::facade::indexes::DerivedIndexMaintenanceBudget;

use super::refusal::WorthQueryHomeProgramTransitionDenial as Denial;

pub(super) fn require_finite_resources(
    resources: DerivedIndexMaintenanceBudget,
) -> Result<(), Denial> {
    if [
        resources.maximum_work_units,
        resources.maximum_cold_record_slots,
        resources.maximum_derived_rows,
    ]
    .iter()
    .any(|limit| !matches!(limit, Some(1..)))
    {
        return Err(Denial::FiniteResourcesRequired);
    }
    Ok(())
}
