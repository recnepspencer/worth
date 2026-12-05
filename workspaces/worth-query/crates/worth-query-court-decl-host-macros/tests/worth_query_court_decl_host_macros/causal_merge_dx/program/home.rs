//! Open either Home medium against the same seeded part program.
use super::*;
use std::path::Path;
use worth_query_host::facade::{
    application_installation::ApplicationBuildIdentity, WorthQueryHomeConfig,
};

pub fn open(directory: Option<&Path>, clock: &WorthQueryAdmissionClock) -> PartHome {
    open_with_material_probes(directory, clock, 0)
}

pub(in crate::causal_merge_dx) fn open_with_material_probes(
    directory: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    material_probes: usize,
) -> PartHome {
    open_with_config(
        directory,
        clock,
        MeasureConfig {
            material_probes,
            ..Default::default()
        },
    )
}

#[derive(Default)]
pub struct MeasureConfig {
    pub material_probes: usize,
    pub publish_outcome: bool,
    pub trace: Option<std::sync::Arc<std::sync::Mutex<Vec<MeasureEvent>>>>,
    pub forbidden_read: Option<ForbiddenRead>,
    pub framed_parts: bool,
    pub settled_inputs: bool,
}

pub(in crate::causal_merge_dx) fn open_with_config(
    directory: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    config: MeasureConfig,
) -> PartHome {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    let framed_parts = config.framed_parts;
    let settled_inputs = config.settled_inputs;
    let config = WorthQueryHomeConfig::new(build, (config,))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, installed| {
            seed(graph, installed)?;
            if framed_parts {
                seed_frames(graph)?;
            }
            if settled_inputs {
                seed_gauge(graph)?;
            }
            Ok(())
        });
    match directory {
        Some(path) => PartHome::open_directory(path, config),
        None => PartHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("part Home opens: {denial:?}"))
}
