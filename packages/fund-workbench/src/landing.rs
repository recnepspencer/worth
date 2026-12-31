//! The only place where the fund lands a reviewed intake.
use crate::{FundProgram, STAGING};
use worth_jobs::{Error, JobHost};
use worth_query_host::{Approval, BranchId, ConflictReview, Receipt, Session};

pub fn review_var(
    jobs: &JobHost<FundProgram>,
    lead: &Session<FundProgram>,
    intake: BranchId,
) -> Result<ConflictReview<FundProgram>, Error> {
    jobs.intakes().preview_land(lead, intake)
}

pub fn land_var(
    jobs: &JobHost<FundProgram>,
    lead: &Session<FundProgram>,
    review: ConflictReview<FundProgram>,
    approval: &Approval,
) -> Result<Receipt, Error> {
    jobs.intakes().land(STAGING, lead, review, Some(approval))
}
