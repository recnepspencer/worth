//! Policies the typed Home resolves from its program before opening.
use super::WorthQueryHomeConfig;
use crate::InstallableProgram;
use worth_query_execution::facade::application_contribution::WorthQueryApplicationContributionTuple;

impl<Program> WorthQueryHomeConfig<'_, Program::Schema, Program>
where
    Program: InstallableProgram,
    Program::Contributions: WorthQueryApplicationContributionTuple<Program::Schema>,
{
    /// Refuses the program's merge policies before anything of a Home is created,
    /// where its schema cannot hold them. A [`crate::Home`] always does.
    pub fn checking_merge_policies(mut self) -> Self {
        self.merge_policies = Some(crate::program::check_merge_policies::<Program>);
        self
    }

    /// Install the program's fork authorization when opening the Home directly.
    /// An explicit fork authorization takes precedence. A [`crate::Home`] applies
    /// the program's default automatically.
    pub fn with_program_fork_authorization(mut self) -> Self {
        if self.fork_authorization.is_none() {
            self.fork_authorization = Program::fork_authorization();
        }
        self
    }
    pub(crate) fn with_program_branch_authorization(mut self) -> Self {
        if self.branch_authorization.is_none() {
            self.branch_authorization = Program::branch_authorization();
        }
        self
    }
}
