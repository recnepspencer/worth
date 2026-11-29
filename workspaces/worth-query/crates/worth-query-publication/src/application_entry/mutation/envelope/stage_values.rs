//! A stage's typed value is visible only with its envelope's matching outcome.
use super::*;
use std::sync::OnceLock;

pub(super) struct StageValues<R, D> {
    pub(super) run: AuthoredStageRunSlot<R, D>,
    pub(super) settled: Arc<SettledStage<R, D>>,
}

impl<R, D> Default for StageValues<R, D> {
    fn default() -> Self {
        Self {
            run: Arc::default(),
            settled: Arc::default(),
        }
    }
}

pub(super) struct SettledStage<R, D> {
    pub(super) result: OnceLock<RetainedAuthoredStageResult<R>>,
    pub(super) denial: OnceLock<D>,
}

impl<R, D> Default for SettledStage<R, D> {
    fn default() -> Self {
        Self {
            result: OnceLock::new(),
            denial: OnceLock::new(),
        }
    }
}

pub(super) type StageCustody = Arc<dyn Send + Sync>;

impl<R: Send + Sync + 'static, D: Send + Sync + 'static> StageValues<R, D> {
    pub(super) fn retain_commit(&self) -> StageCustody {
        if let Some(AuthoredStageRun::Candidate(value)) = self.take_run() {
            self.settled.result.get_or_init(|| value);
        }
        self.settled.clone()
    }

    pub(super) fn retain_denial(&self, denial: D) -> StageCustody {
        self.settled.denial.get_or_init(|| denial);
        self.settled.clone()
    }

    pub(super) fn take_run(&self) -> Option<AuthoredStageRun<R, D>> {
        self.run
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
}
