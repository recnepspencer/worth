//! The fold of the recorded catalog. Records are facts already durable.
use super::candidate_checkpoint::{admit_candidate_record, CandidateRefusal, CandidateStep};
use super::record::HomeForkRecord;
use super::{HomeForkDenial as Denial, HomeForkManifest};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

mod checkpoint;
use worth_runtime_world::facade::PinId;

/// A fork's identity inside its Home: the position that declared it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HomeForkId(pub(super) u64);

impl HomeForkId {
    pub const fn ordinal(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomeForkPhase {
    /// Declared; its root may be pinned and its branch may exist.
    Declared,
    Published,
    /// Its branch and pin are being released.
    Retiring,
    Retired,
}

#[derive(Clone, Debug)]
pub struct HomeForkEntry {
    pub id: HomeForkId,
    pub manifest: Arc<HomeForkManifest>,
    pub phase: HomeForkPhase,
    pub pin: Option<PinId>,
    /// The fork clock's last recorded reading.
    pub clock_unix_nanos: Option<u64>,
    /// The program a dry run was prepared for. Whether it happened is decided
    /// by the program the fork's branch runs, never by this record.
    pub dry_run_target: Option<[u8; 32]>,
    _memory: Option<Arc<ExecutionMemoryReservation>>,
}

#[derive(Default)]
pub(super) struct HomeForkLedger {
    position: u64,
    digest: [u8; 32],
    entries: BTreeMap<HomeForkId, HomeForkEntry>,
    children: BTreeMap<HomeForkId, usize>,
    live_names: BTreeMap<String, HomeForkId>,
    unsettled: BTreeSet<HomeForkId>,
}

impl HomeForkLedger {
    pub(super) const fn position(&self) -> u64 {
        self.position
    }

    pub(super) const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub(super) fn entries(&self) -> Vec<HomeForkEntry> {
        self.entries.values().cloned().collect()
    }

    pub(super) fn unsettled(&self) -> Vec<HomeForkId> {
        self.unsettled.iter().copied().collect()
    }

    pub(super) fn entry(&self, id: HomeForkId) -> Result<&HomeForkEntry, Denial> {
        self.entries.get(&id).ok_or_else(|| {
            if id.0 != 0 && id.0 <= self.position {
                Denial::ForkExpired
            } else {
                Denial::ForkUnknown
            }
        })
    }

    /// The fork, not retired, that a caller knows by `name`.
    pub(super) fn named(&self, name: &str) -> Option<&HomeForkEntry> {
        self.entry(*self.live_names.get(name)?).ok()
    }

    /// Refuse a record before it is written. `apply` then cannot refuse it.
    pub(super) fn check(&self, record: &HomeForkRecord) -> Result<(), Denial> {
        match record {
            HomeForkRecord::Declared(manifest) => self.check_declaration(manifest),
            HomeForkRecord::Pinned { fork, .. } => self.require(*fork, HomeForkPhase::Declared),
            HomeForkRecord::Published { fork } => {
                self.require(*fork, HomeForkPhase::Declared)?;
                match self.entry(*fork)?.pin {
                    Some(_) => Ok(()),
                    None => Err(Denial::Malformed),
                }
            }
            HomeForkRecord::ClockSet { fork, unix_nanos } => {
                self.require(*fork, HomeForkPhase::Published)?;
                match self.entry(*fork)?.clock_unix_nanos {
                    None => Err(Denial::NoControlledClock),
                    Some(now) if *unix_nanos < now => Err(Denial::ClockMovedBackward),
                    Some(_) => Ok(()),
                }
            }
            HomeForkRecord::DryRunPrepared { fork, .. } => {
                self.require(*fork, HomeForkPhase::Published)?;
                self.candidate(*fork, CandidateStep::Prepare)
            }
            HomeForkRecord::DryRunVoided { fork } => self.candidate(*fork, CandidateStep::Void),
            HomeForkRecord::Retiring { fork } => match self.entry(*fork)?.phase {
                HomeForkPhase::Declared | HomeForkPhase::Published => Ok(()),
                HomeForkPhase::Retiring | HomeForkPhase::Retired => Err(Denial::ForkExpired),
            },
            HomeForkRecord::Retired { fork } => self.require(*fork, HomeForkPhase::Retiring),
        }
    }

    fn check_declaration(&self, manifest: &HomeForkManifest) -> Result<(), Denial> {
        manifest.validate()?;
        if self.named(&manifest.name).is_some() {
            return Err(Denial::NameInUse);
        }
        let parent = match manifest.parent {
            None => None,
            Some(parent) => match self.entries.get(&parent) {
                Some(parent) if parent.phase == HomeForkPhase::Published => {
                    Some(parent.manifest.isolation)
                }
                _ => return Err(Denial::ParentUnavailable),
            },
        };
        match manifest.isolation.admits_under(parent) {
            true => Ok(()),
            false => Err(Denial::IsolationWidened),
        }
    }

    fn require(&self, fork: HomeForkId, phase: HomeForkPhase) -> Result<(), Denial> {
        match self.entry(fork)?.phase {
            actual if actual == phase => Ok(()),
            HomeForkPhase::Retiring | HomeForkPhase::Retired => Err(Denial::ForkExpired),
            HomeForkPhase::Declared | HomeForkPhase::Published => Err(Denial::Malformed),
        }
    }

    /// Fold one durable record at the next position.
    pub(super) fn apply(
        &mut self,
        position: u64,
        digest: [u8; 32],
        record: HomeForkRecord,
        memory: Option<Arc<ExecutionMemoryReservation>>,
    ) -> Result<(), Denial> {
        if self.position.checked_add(1) != Some(position) {
            return Err(Denial::Malformed);
        }
        self.check(&record)?;
        match record {
            HomeForkRecord::Declared(manifest) => {
                let id = HomeForkId(position);
                if let Some(parent) = manifest.parent {
                    self.attach_child(parent)?;
                }
                self.live_names.insert(manifest.name.clone(), id);
                self.unsettled.insert(id);
                self.entries.insert(
                    id,
                    HomeForkEntry {
                        id,
                        phase: HomeForkPhase::Declared,
                        pin: None,
                        clock_unix_nanos: manifest.clock_unix_nanos,
                        dry_run_target: None,
                        manifest: Arc::new(manifest),
                        _memory: memory,
                    },
                );
            }
            HomeForkRecord::Pinned { fork, pin } => self.entry_mut(fork)?.pin = Some(pin),
            HomeForkRecord::Published { fork } => {
                self.entry_mut(fork)?.phase = HomeForkPhase::Published;
                self.unsettled.remove(&fork);
            }
            HomeForkRecord::ClockSet { fork, unix_nanos } => {
                self.entry_mut(fork)?.clock_unix_nanos = Some(unix_nanos);
            }
            HomeForkRecord::DryRunPrepared { fork, target } => {
                self.entry_mut(fork)?.dry_run_target = Some(target);
            }
            HomeForkRecord::DryRunVoided { fork } => self.entry_mut(fork)?.dry_run_target = None,
            HomeForkRecord::Retiring { fork } => {
                self.entry_mut(fork)?.phase = HomeForkPhase::Retiring;
                self.unsettled.insert(fork);
            }
            HomeForkRecord::Retired { fork } => {
                let manifest = Arc::clone(&self.entry(fork)?.manifest);
                self.live_names.remove(&manifest.name);
                self.entry_mut(fork)?.phase = HomeForkPhase::Retired;
                self.unsettled.remove(&fork);
                self.release_retired(fork);
            }
        }
        self.position = position;
        self.digest = digest;
        Ok(())
    }

    fn attach_child(&mut self, parent: HomeForkId) -> Result<(), Denial> {
        self.entry(parent)?;
        *self.children.entry(parent).or_insert(0) += 1;
        Ok(())
    }

    fn release_retired(&mut self, mut fork: HomeForkId) {
        while self.entries.get(&fork).is_some_and(|entry| {
            entry.phase == HomeForkPhase::Retired && !self.children.contains_key(&fork)
        }) {
            let entry = self.entries.remove(&fork).expect("retired fork exists");
            let Some(parent) = entry.manifest.parent else {
                break;
            };
            let count = self
                .children
                .get_mut(&parent)
                .expect("parent has this child");
            *count -= 1;
            if *count == 0 {
                self.children.remove(&parent);
            }
            fork = parent;
        }
    }

    fn entry_mut(&mut self, id: HomeForkId) -> Result<&mut HomeForkEntry, Denial> {
        self.entries.get_mut(&id).ok_or(Denial::ForkUnknown)
    }

    /// Admit a record of the fork's dry run against the run it has pending.
    fn candidate(&self, fork: HomeForkId, step: CandidateStep) -> Result<(), Denial> {
        let pending = self.entry(fork)?.dry_run_target.is_some();
        admit_candidate_record(pending, step).map_err(|refusal| match refusal {
            CandidateRefusal::AlreadyPrepared => Denial::DryRunPrepared,
            CandidateRefusal::NothingPrepared => Denial::Malformed,
        })
    }

    /// Walk only the live name index, starting immediately after the cursor.
    pub(super) fn live_entries_after(
        &self,
        after: Option<&str>,
    ) -> impl Iterator<Item = &HomeForkEntry> {
        use std::ops::Bound::{Excluded, Unbounded};
        self.live_names
            .range::<str, _>((after.map_or(Unbounded, Excluded), Unbounded))
            .map(|(_, id)| &self.entries[id])
    }
}

pub(super) fn reserve_entry(
    execution: &ExecutionRequest<'_, '_>,
    manifest: &HomeForkManifest,
) -> Result<Option<Arc<ExecutionMemoryReservation>>, Denial> {
    // The entry, immutable manifest and text, plus its three ordered indexes.
    let fixed = std::mem::size_of::<HomeForkEntry>()
        + std::mem::size_of::<HomeForkManifest>()
        + 24 * std::mem::size_of::<usize>();
    let bytes = fixed + super::record::manifest_len(manifest) + manifest.name.len();
    execution
        .reserve_retained_memory(bytes as u64)
        .map(|held| held.map(Arc::new))
        .map_err(Denial::Execution)
}
