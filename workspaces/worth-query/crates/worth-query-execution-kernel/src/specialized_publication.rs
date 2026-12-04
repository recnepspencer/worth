//! The one publication boundary for already-materialized specialized programs.

use worth_execution::ExecutionRequest;

mod sealed {
    pub(super) trait Sealed {}
    impl Sealed for super::LifecyclePublication {}
}

/// Kernel receiver for specialized publication. The domain supplies its typed
/// preparation carrier and its own outcome projection.
pub struct LifecyclePublication;

#[allow(
    private_bounds,
    reason = "only the kernel's receiver may run the specialized publication contract"
)]
pub trait SpecializedProgram<Prepared>: sealed::Sealed {
    type Outcome;

    fn settle(execution: &ExecutionRequest<'_, '_>, prepared: Prepared) -> Self::Outcome;
}

/// Move-only custody of a materialized specialized program. Read-only
/// inspection cannot convert the candidate to an ordinary publication.
pub struct PreparedSpecialization<Program> {
    program: Program,
}

impl<Program> PreparedSpecialization<Program> {
    #[doc(hidden)]
    pub fn seal_specialized(program: Program) -> Self {
        Self { program }
    }

    /// Authentication enriches the admitted candidate before publication.
    #[doc(hidden)]
    pub fn with_specialized_authentication<R>(
        &mut self,
        authenticate: impl FnOnce(&mut Program) -> R,
    ) -> R {
        authenticate(&mut self.program)
    }

    /// The installed body can enrich the candidate without releasing custody.
    #[doc(hidden)]
    pub fn refine_specialized<E>(
        self,
        refine: impl FnOnce(Program) -> Result<Program, E>,
    ) -> Result<Self, E> {
        let program = refine(self.program)?;
        Ok(Self { program })
    }

    #[doc(hidden)]
    pub fn unseal_specialized(self) -> Program {
        self.program
    }
}

impl<Program> std::ops::Deref for PreparedSpecialization<Program> {
    type Target = Program;

    fn deref(&self) -> &Program {
        &self.program
    }
}
