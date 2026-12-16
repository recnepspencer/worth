//! Opening a simulated process: recovery under a seeded crash plan,
//! retried through crashes inside recovery itself, every open checked
//! against the model.

use dst_court::{Rng, Trace};
use worth_store::{Error, FaultEffect, FaultPlan, RamDisk, RamMedia, Store, StoreConfig};

use super::model::Model;
use super::{blobs, crashed, Process};

/// Opens a process on the disk, retrying through crashes injected into
/// recovery itself, and checks the recovered state against the model.
pub(super) fn open(
    disk: &RamDisk,
    config: &StoreConfig,
    model: &mut Model,
    rng: &mut Rng,
    trace: &mut Trace,
    old: Option<Process>,
) -> Process {
    // The old process, its store included, dies before the new one opens.
    let staging = old.map(|p| p.staging).unwrap_or_default();
    reopen(disk, config, model, rng, trace, staging)
}

/// [`open`] for a process already dead, keeping only its blob staging.
pub(super) fn reopen(
    disk: &RamDisk,
    config: &StoreConfig,
    model: &mut Model,
    rng: &mut Rng,
    trace: &mut Trace,
    mut staging: blobs::Staging,
) -> Process {
    loop {
        let plan = if rng.chance(3, 4) {
            let effect = match rng.index(3) {
                0 => FaultEffect::CrashBefore,
                1 => FaultEffect::CrashAfter,
                _ => FaultEffect::TornWrite {
                    keep: rng.index(80),
                },
            };
            // Some crashes land inside recovery itself, most later.
            let reach = if rng.chance(1, 4) { 12 } else { 250 };
            FaultPlan::crash_at_step(1 + rng.below(reach), effect)
        } else {
            FaultPlan::none()
        };
        if let Some(store) = open_under(disk, config, plan, model, &mut staging, trace) {
            return Process::new(store, staging);
        }
    }
}

/// One open under `plan`, its recovered state checked against the model;
/// `None` when the media crashed during the open or its checks.
pub(super) fn open_under(
    disk: &RamDisk,
    config: &StoreConfig,
    plan: FaultPlan,
    model: &mut Model,
    staging: &mut blobs::Staging,
    trace: &mut Trace,
) -> Option<Store> {
    trace.note(format_args!("open with {plan:?}"));
    let (store, recovery) = match Store::open(RamMedia::with_faults(disk, plan), config.clone()) {
        Ok(opened) => opened,
        Err(Error::Crashed) => {
            trace.note("crashed during recovery");
            disk.crash();
            return None;
        }
        Err(error) => panic!("recovery refused: {error:?}"),
    };
    let checked = model
        .recover(&store, &recovery)
        .and_then(|()| model.check_blobs(&store));
    blobs::reopened(staging, &store);
    if crashed(checked, "checks after open").is_err() {
        disk.crash();
        return None;
    }
    Some(store)
}

impl Process {
    pub(super) fn new(store: Store, staging: blobs::Staging) -> Self {
        Self {
            store,
            pending: Vec::new(),
            roots: Vec::new(),
            frames: Vec::new(),
            staging,
        }
    }
}
