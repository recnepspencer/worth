#![forbid(unsafe_code)]

#[macro_use]
mod record_store_admission_macros;
#[allow(dead_code, unused_imports)]
#[path = "allocation_probe/mod.rs"]
pub mod allocation_probe;
#[allow(dead_code, unused_imports)]
#[path = "child_process/mod.rs"]
pub mod child_process;
#[allow(dead_code, unused_imports)]
#[path = "durability_admission/mod.rs"]
pub mod durability_admission;
#[allow(dead_code, unused_imports)]
#[path = "durable_frame_oracle/mod.rs"]
pub mod durable_frame_oracle;
#[allow(dead_code, unused_imports)]
#[path = "durable_publication/mod.rs"]
pub mod durable_publication;
pub mod executables;
#[allow(dead_code, unused_imports)]
#[path = "fixture/mod.rs"]
pub mod fixture;
#[allow(dead_code, unused_imports)]
#[path = "integrity_scrub/mod.rs"]
pub mod integrity_scrub;
#[allow(dead_code, unused_imports)]
#[path = "physical_blob_journeys/mod.rs"]
pub mod physical_blob_journeys;
#[allow(dead_code, unused_imports)]
#[path = "physical_record_journeys/mod.rs"]
pub mod physical_record_journeys;
#[allow(dead_code, unused_imports)]
#[path = "physical_work/mod.rs"]
pub mod physical_work;
#[allow(dead_code, unused_imports)]
#[path = "publication_metadata_oracle/mod.rs"]
pub mod publication_metadata_oracle;
#[allow(dead_code, unused_imports)]
#[path = "scale_support/mod.rs"]
pub mod scale_support;
#[allow(dead_code, unused_imports)]
#[path = "scenario_process_evidence/mod.rs"]
pub mod scenario_process_evidence;
#[allow(dead_code, unused_imports)]
#[path = "stream_fixture/mod.rs"]
pub mod stream_fixture;

mod prebuilt_inspector;
pub use prebuilt_inspector::STORE_INSPECTOR;
