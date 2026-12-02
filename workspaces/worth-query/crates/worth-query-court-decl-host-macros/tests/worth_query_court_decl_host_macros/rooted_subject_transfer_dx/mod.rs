//! Adversarial courts for transferring a workflow-enrolled subject between
//! rooted parent sites (`BWI` -> `ZRH`) across both InMemory and cold
//! Directory close and reopen.
mod controls;
mod courts;
mod enroll;
mod grants;
mod program;
mod schema;
mod signing;
mod transfer;
mod workflow;

use worth_query_decl::facade::application_schema::CanonicalTimestamp;

pub const BWI: &str = "BWI";
pub const ZRH: &str = "ZRH";

fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> CanonicalTimestamp {
    CanonicalTimestamp::from_ymd_hms_micros(year, month, day, hour, minute, 0, 0).unwrap()
}
