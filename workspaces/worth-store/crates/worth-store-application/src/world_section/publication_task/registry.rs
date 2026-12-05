//! Owns the retained publication task for each World journal.
use super::*;
use worth_foundational::facade::WorldDurableJournal;
use worth_store_ordered_journal::facade::OrderedJournalName;

#[derive(Default)]
pub(crate) struct WorldPublications {
    branches: Mutex<Option<Arc<WorldPublicationTask>>>,
    custody: Mutex<Option<Arc<WorldPublicationTask>>>,
    occurrences: Mutex<Option<Arc<WorldPublicationTask>>>,
}
impl WorldPublications {
    pub(crate) fn posture(&self) -> worth_runtime_world::facade::WorldPublicationTaskPosture {
        use worth_runtime_world::facade::WorldPublicationTaskPosture as Posture;
        for slot in [&self.branches, &self.custody, &self.occurrences] {
            let Ok(slot) = slot.try_lock() else {
                return Posture::Busy;
            };
            if let Some(task) = slot.as_ref() {
                let Ok(state) = task.state.try_lock() else {
                    return Posture::Busy;
                };
                if let Some(refusal) =
                    state.replacement_refusal(task.driver.load(Ordering::Acquire))
                {
                    return match refusal {
                        Denial::PublicationBusy if task.driver.load(Ordering::Acquire) => {
                            Posture::Busy
                        }
                        _ => Posture::Unsettled,
                    };
                }
            }
        }
        Posture::Terminal
    }
    fn tasks(&self) -> Vec<Arc<WorldPublicationTask>> {
        [&self.branches, &self.custody, &self.occurrences]
            .into_iter()
            .filter_map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .collect()
    }
    pub(in crate::world_section) fn settle_for_close(&self, serving: &ServingPhysicalRuntime) {
        for task in self.tasks() {
            let Some(_driver) = task.try_driver() else {
                continue;
            };
            task.resume();
            if task.observation().is_some() && !task.pending() {
                continue;
            }
            task.stop();
            let name = OrderedJournalName::new(task.subject.journal().name())
                .expect("closed World journal");
            if let Ok(journal) = serving.ordered_journal(name) {
                crate::world_section::publication::advance(&task, &journal);
                let _ = task.observation();
            }
        }
    }
    fn slot(&self, journal: WorldDurableJournal) -> &Mutex<Option<Arc<WorldPublicationTask>>> {
        match journal {
            WorldDurableJournal::Branches => &self.branches,
            WorldDurableJournal::Custody => &self.custody,
            WorldDurableJournal::Occurrences => &self.occurrences,
        }
    }

    pub(in crate::world_section) fn has_pending_task(&self, journal: WorldDurableJournal) -> bool {
        self.slot(journal)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|task| task.pending())
    }

    pub(in crate::world_section) fn discard_unstarted_busy(
        &self,
        task: &Arc<WorldPublicationTask>,
    ) {
        let mut slot = self
            .slot(task.subject.journal())
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert!(slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, task)));
        task.restore(Endpoint::NoEffect);
        *slot = None;
    }

    pub(in crate::world_section) fn task(
        &self,
        subject: &WorldDurableArtifact,
    ) -> Result<Arc<WorldPublicationTask>, Denial> {
        let mut slot = self
            .slot(subject.journal())
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(task) = slot.as_ref() {
            if task.subject.same_subject(subject) {
                return Ok(task.clone());
            }
            if let Some(refusal) = task.replacement_refusal() {
                return Err(refusal);
            }
        }
        let task = Arc::new(WorldPublicationTask {
            subject: subject.clone(),
            state: Mutex::new(TaskState::default()),
            driver: AtomicBool::new(false),
        });
        let retired = slot.replace(task.clone());
        drop(slot);
        drop(retired);
        Ok(task)
    }
}
