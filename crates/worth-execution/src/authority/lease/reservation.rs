//! Workers and memory a pattern holds on the process ledger and a lease's
//! lineage. Workers are checked on every level before memory. A run's entry
//! never waits on workers: finding none free, it runs inline on the thread
//! that asked, which exists whatever the ledger says, and holds only its
//! memory. Only an extra slot a run tries to add is refused as busy.

use std::sync::Arc;

use super::{room, AuthorityInner, ChargedLineage, ExecutionResourceLease, LeaseDenial};

#[cfg(test)]
mod tests;

/// What a reservation does when the workers it claims are taken.
pub(in crate::authority) trait OnBusy {
    type Refusal: From<LeaseDenial>;

    /// `Ok` drops the worker claim and holds the memory alone.
    fn busy() -> Result<(), Self::Refusal>;
}

/// A run's entry: busy workers send it inline on its own thread.
pub(in crate::authority) enum RunInline {}

impl OnBusy for RunInline {
    type Refusal = LeaseDenial;

    fn busy() -> Result<(), LeaseDenial> {
        Ok(())
    }
}

/// An extra worker slot: busy workers refuse it.
pub(in crate::authority) enum ClaimSlot {}

impl OnBusy for ClaimSlot {
    type Refusal = SlotRefusal;

    fn busy() -> Result<(), SlotRefusal> {
        // The dispatcher absorbs this answer by running with fewer workers.
        Err(SlotRefusal::WorkersBusy)
    }
}

/// Why an extra worker slot was not claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotRefusal {
    /// Every worker the process or the lease's lineage admits is in use.
    WorkersBusy,
    Denied(LeaseDenial),
}

impl From<LeaseDenial> for SlotRefusal {
    fn from(denial: LeaseDenial) -> Self {
        Self::Denied(denial)
    }
}

/// Workers and memory one reservation charges until it drops.
pub(crate) struct ResourceReservation {
    pub(super) authority: Arc<AuthorityInner>,
    pub(super) memory: Option<ReservedMemory>,
    pub(super) worker_lineage: ChargedLineage,
    pub(super) worker_count_per_node: usize,
    pub(super) process_workers: usize,
}

pub(super) struct ReservedMemory {
    pub(super) lineage: ChargedLineage,
    pub(super) bytes: u64,
}

impl Drop for ResourceReservation {
    fn drop(&mut self) {
        let mut ledger = self
            .authority
            .ledger
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        ledger.active_workers -= self.process_workers;
        if let Some(memory) = &self.memory {
            if memory.bytes != 0
                && let Some(budget) = memory
                    .lineage
                    .ids()
                    .find_map(|id| ledger.serial_budgets.get(&id))
            {
                let _ = budget.resize(memory.bytes, 0);
            }
            ledger.charged_memory_bytes -= memory.bytes;
        }
        for id in self.worker_lineage.ids() {
            let usage = ledger.nodes.get_mut(&id).expect("reservation has a node");
            usage.active_workers -= self.worker_count_per_node;
        }
        if let Some(memory) = &self.memory {
            for id in memory.lineage.ids() {
                let usage = ledger.nodes.get_mut(&id).expect("reservation has a node");
                usage.charged_memory_bytes -= memory.bytes;
            }
        }
        let memory_nodes = self.memory.iter().flat_map(|memory| memory.lineage.ids());
        for id in self.worker_lineage.ids().chain(memory_nodes) {
            ledger.retire_if_idle(id);
        }
        let retired = ledger.take_unused_nodes();
        drop(ledger);
        drop(retired);
    }
}

impl ExecutionResourceLease<'_> {
    pub(super) fn reserve<Busy: OnBusy>(
        &self,
        process_workers: usize,
        worker_nodes: ChargedLineage,
        worker_count_per_node: usize,
        memory_bytes: Option<u64>,
    ) -> Result<ResourceReservation, Busy::Refusal> {
        if process_workers == 0 && worker_count_per_node == 0 && memory_bytes == Some(0) {
            return Ok(ResourceReservation {
                authority: Arc::clone(&self.authority),
                memory: Some(ReservedMemory {
                    lineage: ChargedLineage::empty(),
                    bytes: 0,
                }),
                worker_lineage: ChargedLineage::empty(),
                worker_count_per_node: 0,
                process_workers: 0,
            });
        }
        let lineage = self.lineage();
        let config = self.authority.config;
        let mut ledger = self
            .authority
            .ledger
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let fits = |used: usize, added: usize, limit: usize| {
            used.checked_add(added).is_some_and(|count| count <= limit)
        };
        let workers_fit = fits(
            ledger.active_workers,
            process_workers,
            config.max_workers.get(),
        ) && lineage.clone().all(|node| {
            let used = ledger
                .nodes
                .get(&node.id)
                .map_or(0, |usage| usage.active_workers);
            let added = if worker_nodes.contains(node.id) {
                worker_count_per_node
            } else {
                0
            };
            fits(used, added, node.max_workers)
        });
        let (process_workers, worker_nodes, worker_count_per_node) = if workers_fit {
            (process_workers, worker_nodes, worker_count_per_node)
        } else {
            Busy::busy()?;
            (0, ChargedLineage::empty(), 0)
        };
        let serial_budget = self.lineage_serial_budget_node();
        if let Some(memory_bytes) = memory_bytes {
            room::check(
                &ledger,
                config.charged_memory_bytes,
                0,
                lineage.clone().map(|node| (node, 0)),
                memory_bytes,
            )
            .map_err(LeaseDenial::MemoryExhausted)?;
            if memory_bytes != 0
                && let Some((_, budget)) = serial_budget
            {
                budget.resize(0, memory_bytes).map_err(|denial| {
                    LeaseDenial::MemoryExhausted(
                        denial.offset_ancestor(lineage.clone().count() as u32),
                    )
                })?;
            }
        }
        ledger.active_workers += process_workers;
        if let Some(bytes) = memory_bytes {
            ledger.charged_memory_bytes += bytes;
        }
        // A node's usage exists only while something holds a non-zero charge
        // on it, and any release that empties it removes it. A reservation
        // therefore records only the nodes it actually charges: one naming a
        // node it charged nothing would find it removed by another release.
        let worker_nodes = if worker_count_per_node == 0 {
            ChargedLineage::empty()
        } else {
            worker_nodes
        };
        let charged_bytes = memory_bytes.filter(|bytes| *bytes != 0);
        if charged_bytes.is_some()
            && let Some((budget_node_id, budget)) = serial_budget
        {
            ledger
                .serial_budgets
                .entry(budget_node_id)
                .or_insert_with(|| budget.clone());
        }
        for node in lineage.filter(|node| charged_bytes.is_some() || worker_nodes.contains(node.id))
        {
            let usage = ledger.nodes.entry(node.id).or_default();
            if worker_nodes.contains(node.id) {
                usage.active_workers += worker_count_per_node;
            }
            if let Some(bytes) = charged_bytes {
                usage.charged_memory_bytes += bytes;
            }
        }
        Ok(ResourceReservation {
            authority: Arc::clone(&self.authority),
            memory: memory_bytes.map(|bytes| ReservedMemory {
                lineage: if charged_bytes.is_some() {
                    ChargedLineage::whole(&self.node)
                } else {
                    ChargedLineage::empty()
                },
                bytes,
            }),
            worker_lineage: worker_nodes,
            worker_count_per_node,
            process_workers,
        })
    }
}
