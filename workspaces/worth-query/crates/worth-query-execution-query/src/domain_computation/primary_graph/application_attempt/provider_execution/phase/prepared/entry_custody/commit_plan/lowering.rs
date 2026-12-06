use super::*;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialKind;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
    EffectProgramMethodsInternalPort as _,
};

pub(in super::super) struct LoweredCommitPlan<'a> {
    pub(in super::super) idempotency: WorthQueryApplicationIdempotencyBinding,
    pub(in super::super) currentness: Option<WorthQueryElevationCommitCurrentness>,
    pub(in super::super) pending: Option<WorthQueryPendingAftermathCausality>,
    pub(in super::super) coordination:
        Option<&'a WorthQueryApplicationBranchCommitCoordination<'a>>,
    pub(in super::super) expected_head:
        Option<&'a worth_query_execution_contracts::facade::WorthQueryExpectedHead>,
    pub(in super::super) mode: ApplicationCommitMode,
}

impl<Schema: ApplicationSchema, Operation: 'static, Input, Scope>
    CurrentCommitProgram<
        '_,
        '_,
        '_,
        Schema,
        WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    >
where
    Input: Clone + Send + Sync + 'static,
{
    pub(in super::super) fn lower_plan<'a>(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: CommitPlan<'a, Schema>,
    ) -> Result<(Self, LoweredCommitPlan<'a>), WorthQueryApplicationCommitOutcome> {
        let idempotency = plan.idempotency;
        let lowered = match plan.kind {
            CommitKind::Ordinary(ordinary) => {
                let posture = match self.plain_publication_posture() {
                    Some(denial) if denial.kind() == WorthQueryApplicationCommitDenialKind::ElevationTransitionRequired => {
                        return Err(WorthQueryApplicationCommitOutcome::Denied(denial));
                    }
                    posture => posture,
                };
                ordinary.lane.check_envelope_prefix(
                    idempotency,
                    self.application,
                    &self.program,
                )?;
                self = self.admit_publication_lane(execution, &ordinary.lane)?;
                if let Some(denial) = posture {
                    return Err(WorthQueryApplicationCommitOutcome::Denied(denial));
                }
                self.require_original_for_correction_disclosure()?;
                if matches!(ordinary.client, ClientObservation::Retain) {
                    self.program = self.program.with_client_observation();
                }
                if matches!(ordinary.observation, OutputObservation::Retain) {
                    self.program = self.program.with_output_demand_observation();
                }
                let mode = match &ordinary.causality {
                    ApplicationCommitCausality::DryRun => ApplicationCommitMode::DryRun,
                    ApplicationCommitCausality::Ordinary
                    | ApplicationCommitCausality::RecordedCorrection(_) => {
                        ApplicationCommitMode::Publish
                    }
                };
                let pending = ordinary
                    .causality
                    .admit(self.program.read_set().admission())
                    .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
                LoweredCommitPlan {
                    idempotency,
                    currentness: None,
                    pending,
                    coordination: ordinary.lane.coordination(),
                    expected_head: ordinary.expected_head,
                    mode,
                }
            }
            CommitKind::Lifecycle(declared) => {
                let currentness = match declared {
                    WorthQueryElevationCommitCurrentness::None => None,
                    currentness => Some(currentness),
                };
                LoweredCommitPlan {
                    idempotency,
                    currentness,
                    pending: None,
                    coordination: None,
                    expected_head: None,
                    mode: ApplicationCommitMode::Publish,
                }
            }
        };
        Ok((self, lowered))
    }
}
