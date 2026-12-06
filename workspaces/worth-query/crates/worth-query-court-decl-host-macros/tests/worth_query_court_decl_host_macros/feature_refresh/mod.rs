//! An edit that refreshes the parts downstream of it, and what each call cost.
mod atomic_settlement_courts;
pub(super) mod family;
mod graph_law_catalog_court;
pub(super) mod invariant;
mod ledger_courts;
mod program;
mod refresh_courts;
mod schedule_courts;
mod schema;
mod scope_path_courts;

use std::collections::BTreeMap;

use program::{PartHome, PartProgram, SeededPart};
pub(super) use schema::Verb;
use schema::{Edit, PartEditor, PartSchema};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, WorthQueryHostSession,
};

/// A cap no court's shape reaches.
const UNCAPPED: u64 = 1_000_000;

type Session<'home> = WorthQueryHostSession<'home, PartSchema, PartProgram>;

pub(super) struct Shop {
    pub(super) home: PartHome,
    clock: WorthQueryAdmissionClock,
    editor: PartEditor,
}

impl Shop {
    /// Parts `1..=parts` of base 1, already rebuilt. Each link names a
    /// consumer and an earlier part as its source; `caps` limits some parts.
    pub(super) fn open(parts: u64, links: &[(u64, u64)], caps: &[(u64, u64)]) -> Self {
        Self::open_on(None, parts, links, caps)
    }

    fn open_on(
        directory: Option<&std::path::Path>,
        parts: u64,
        links: &[(u64, u64)],
        caps: &[(u64, u64)],
    ) -> Self {
        Self::open_with_inspection(directory, parts, links, caps, &[])
    }

    fn open_with_inspection(
        directory: Option<&std::path::Path>,
        parts: u64,
        links: &[(u64, u64)],
        caps: &[(u64, u64)],
        inspected: &[u64],
    ) -> Self {
        let caps: BTreeMap<_, _> = caps.iter().copied().collect();
        let mut shapes = BTreeMap::new();
        let mut seeded = Vec::new();
        for id in 1..=parts {
            let cap = caps.get(&id).copied().unwrap_or(UNCAPPED);
            let sources = links.iter().filter(|(consumer, _)| *consumer == id);
            let inherited: u64 = sources.map(|(_, source)| shapes[source]).sum();
            let shape = (1 + inherited).min(cap);
            shapes.insert(id, shape);
            seeded.push(SeededPart { id, cap, shape });
        }
        let clock = WorthQueryAdmissionClock::system();
        let editor = PartEditor::default();
        let home = program::open(directory, &clock, &editor, &seeded, links, inspected);
        Self {
            home,
            clock,
            editor,
        }
    }

    pub(super) fn session(&self) -> Session<'_> {
        self.home
            .local_session(program::local_owner(), &self.clock)
            .expect("the owner opens a local session")
    }

    /// The parts rebuilt since this was last asked, in order.
    fn rebuilt(&self) -> Vec<u64> {
        std::mem::take(&mut *self.editor.rebuilt.lock().unwrap())
    }

    /// The shapes of parts `1..=parts` on the active branch.
    pub(super) fn shapes(&self, parts: u64) -> Vec<u64> {
        let session = self.session();
        (1..=parts)
            .map(|part| {
                *session
                    .read::<family::PartShape>(&part, &())
                    .expect("the owner reads a shape")
            })
            .collect()
    }
}

pub(super) fn edit(part: u64, verb: Verb) -> Edit {
    Edit { part, verb }
}
