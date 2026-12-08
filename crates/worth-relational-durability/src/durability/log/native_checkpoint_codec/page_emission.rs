//! Distinguishes emitted pages from pages already selected by the destination.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_execution::ExecutionImmutableBytes;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator as Locator;
use worth_relational_storage::internal_port::storage::{
    data::RelationalStorageUnavailableCause as Cause,
    residency::chunked::member_io::ChunkMemberSink,
};

use crate::durability::data::RelationalCheckpointMember;

pub(super) struct PageEmission<'a> {
    sink: &'a mut dyn ChunkMemberSink,
    held: &'a dyn Fn(Locator) -> bool,
    emitted: BTreeSet<Locator>,
}

impl<'a> PageEmission<'a> {
    pub(super) fn new(
        sink: &'a mut dyn ChunkMemberSink,
        held: &'a dyn Fn(Locator) -> bool,
    ) -> Self {
        Self {
            sink,
            held,
            emitted: BTreeSet::new(),
        }
    }

    pub(super) fn emitted(&self, locator: Locator) -> bool {
        self.emitted.contains(&locator)
    }
}

impl ChunkMemberSink for PageEmission<'_> {
    fn put(&mut self, locator: Locator, bytes: Vec<u8>) -> Result<(), Cause> {
        if !(self.held)(locator) && self.emitted.insert(locator) {
            self.sink.put(locator, bytes)?;
        }
        Ok(())
    }
}

/// Legacy in-memory capture assembles its output in descriptor order from
/// the same emitter used by Complete capture.
pub(super) fn retained(
    locators: impl IntoIterator<Item = Locator>,
    bytes: Vec<(Locator, Vec<u8>)>,
) -> Vec<RelationalCheckpointMember> {
    let written: BTreeMap<_, _> = bytes
        .into_iter()
        .map(|(locator, bytes)| {
            let bytes =
                ExecutionImmutableBytes::from_external_bytes(Arc::new(bytes.into_boxed_slice()));
            (locator, bytes)
        })
        .collect();
    locators
        .into_iter()
        .map(|locator| match written.get(&locator) {
            Some(bytes) => RelationalCheckpointMember::New {
                locator,
                bytes: bytes.clone(),
            },
            None => RelationalCheckpointMember::Carried { locator },
        })
        .collect()
}
