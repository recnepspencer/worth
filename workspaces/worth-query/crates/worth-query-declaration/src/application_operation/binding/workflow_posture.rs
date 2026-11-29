use std::marker::PhantomData;

use super::ApplicationWorkflowExecutionRequirements;

/// Installation posture of one mutation binding. Runtime authority is admitted
/// separately on the exact product occurrence.
pub enum WorkflowPosture<Schema> {
    Direct,
    Program,
    Control,
    Guarded {
        requirements: fn() -> ApplicationWorkflowExecutionRequirements,
        schema: PhantomData<fn() -> Schema>,
    },
}

impl<Schema> WorkflowPosture<Schema> {
    pub const fn guarded(requirements: fn() -> ApplicationWorkflowExecutionRequirements) -> Self {
        Self::Guarded {
            requirements,
            schema: PhantomData,
        }
    }

    pub const fn requires_program(&self) -> bool {
        !matches!(self, Self::Direct)
    }

    pub const fn requires_workflow_authority(&self) -> bool {
        matches!(self, Self::Guarded { .. })
    }

    pub const fn is_control(&self) -> bool {
        matches!(self, Self::Control)
    }

    pub fn execution_requirements(&self) -> ApplicationWorkflowExecutionRequirements {
        match self {
            Self::Guarded { requirements, .. } => requirements(),
            Self::Direct | Self::Program | Self::Control => {
                ApplicationWorkflowExecutionRequirements::not_applicable()
            }
        }
    }
}
