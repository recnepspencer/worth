//! `owned(key = .., cascade_delete = true)`: children keyed under one owner,
//! read by key or in key order, and deleted with their owner in one commit.
mod cascade_authority_court;
mod cascade_court;
mod footprint_court;
mod handler;
mod merge_court;
mod ordering_court;
mod ownership_declaration_court;
mod ownership_evidence;
mod program;
mod retained_children_court;
mod scale_court;
mod schema;
mod uniqueness_court;

use std::sync::atomic::{AtomicU64, Ordering};

use program::{open_memory, owner, RunDenial, SketchHome};
use schema::{EditSketch, Verb};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;

struct Desk {
    home: SketchHome,
    clock: WorthQueryAdmissionClock,
}

impl Desk {
    fn new() -> Self {
        let clock = WorthQueryAdmissionClock::system();
        Self {
            home: open_memory(&clock),
            clock,
        }
    }

    fn edit(&self, sketch: u64, verb: Verb) -> Result<(), RunDenial> {
        // One key per request, so a racing edit never borrows its rival's.
        static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
        let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
        let owner = owner(&self.home, &self.clock);
        self.home
            .session(owner)
            .run_with_key(EditSketch { sketch, verb }, &key)
            .map(drop)
    }

    fn add(&self, sketch: u64, keys: &[&str]) -> Result<(), RunDenial> {
        let keys = keys.iter().map(|key| (*key).to_owned()).collect();
        self.edit(
            sketch,
            Verb::Add {
                keys,
                marked: false,
            },
        )
    }

    fn lists(&self, sketch: u64) -> Vec<String> {
        self.edit(sketch, Verb::List).expect("the sketch lists");
        handler::observed().keys
    }

    fn holds(&self, sketch: u64, key: &str) -> bool {
        let key = key.to_owned();
        self.edit(sketch, Verb::Lookup { key })
            .expect("the lookup commits");
        handler::observed().present.expect("the lookup decided")
    }
}
