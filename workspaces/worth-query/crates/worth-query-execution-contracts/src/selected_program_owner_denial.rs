#[derive(Debug)]
pub enum WorthQuerySelectedProgramOwnerDenial {
    ProductSelection(crate::product_branch_denial::WorthQueryProductBranchAdmissionDenial),
    Inspection(crate::facade::WorthQuerySelectedProgramInspectionDenial),
    InstalledOwnerUnavailable,
    UndeclaredOutputRoot,
}
