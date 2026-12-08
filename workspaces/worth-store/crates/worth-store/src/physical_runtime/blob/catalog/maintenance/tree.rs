use std::num::NonZeroU64;

#[cfg(test)]
mod allocation_test_ports;
pub(in crate::physical_runtime::blob::catalog) mod editor;
mod insertion;
mod leaf_cells;
pub(in crate::physical_runtime::blob::catalog) mod replacements;
pub(in crate::physical_runtime) use insertion::{
    insert_registered_node, write_registered_cell, InsertedLayoutTree, InsertionSource,
    LayoutCellWrite,
};
mod retirement;
#[cfg(feature = "certification-test-authority")]
pub(in crate::physical_runtime) use retirement::retire_selected_tree;
pub use retirement::DeferredDerivedRetirementCause;
pub(in crate::physical_runtime) use retirement::{
    admit_directory_retirement, inspect_selected_tree_retirement, AdmittedDirectoryRetirement,
    SelectedTreeRetirement,
};

use worth_store_physical_format::integrity::{
    validate_btree_node, BTreeNodeIntegrityValidation, PhysicalArtifactScope, PhysicalByteRange,
    UntrustedPhysicalArtifact,
};
use worth_store_physical_format::DurableArtifactFamilyId;
use worth_store_physical_format::{BTreeNodeKind, BTreeNodeV1, PersistedRecordIdentity};

use crate::physical_runtime::{
    blob::catalog::PhysicalLayoutPagePort, AdmittedRecordPlacementPolicy,
    MaintenancePhysicalAllocation, PhysicalMutationDeadline, ServingPhysicalRuntime,
};

use super::{
    append::append_layout_record, append::LayoutAppendKind, PhysicalLayoutMaintenanceFailure,
};

const MAXIMUM_HEIGHT: u8 = 5;
// Covers the 4 GiB / 256 KiB heavy lane even with five COW replacements per
// insertion, while keeping a single directory publication's proof bounded.
const MAXIMUM_RETIREMENT_RECORDS: usize = 131_072;

pub(super) struct TreeWriter<'a, 'runtime> {
    runtime: &'a ServingPhysicalRuntime,
    port: &'a PhysicalLayoutPagePort<'runtime>,
    placement: AdmittedRecordPlacementPolicy,
    deadline: PhysicalMutationDeadline,
    maximum_bytes: usize,
    family: DurableArtifactFamilyId,
    family_code: u16,
    expected_shape: (usize, usize),
    _allocation: MaintenancePhysicalAllocation<'a>,
}

impl<'a, 'runtime> TreeWriter<'a, 'runtime> {
    pub(super) fn new(
        runtime: &'a ServingPhysicalRuntime,
        port: &'a PhysicalLayoutPagePort<'runtime>,
        family: DurableArtifactFamilyId,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
        charge_pages: u64,
    ) -> Result<Self, PhysicalLayoutMaintenanceFailure> {
        let registered = runtime
            .registered_btree_family(family)
            .map_err(|_| PhysicalLayoutMaintenanceFailure::UnregisteredFamily(family))?;
        let charge =
            NonZeroU64::new(u64::from(runtime.maximum_inline_record_bytes()) * charge_pages)
                .expect("admitted inline page size and charge are nonzero");
        let allocation = runtime
            .physical_allocations()
            .admit_maintenance(charge)
            .map_err(PhysicalLayoutMaintenanceFailure::WriterAllocation)?;
        Ok(Self {
            runtime,
            port,
            placement,
            deadline,
            maximum_bytes: runtime.maximum_layout_node_bytes(placement),
            family,
            family_code: registered.family_code(),
            expected_shape: registered.cell_shape(),
            _allocation: allocation,
        })
    }

    pub(super) fn read_node(
        &self,
        record: PersistedRecordIdentity,
    ) -> Result<BTreeNodeV1, PhysicalLayoutMaintenanceFailure> {
        let read = self
            .port
            .read_node(record)
            .map_err(PhysicalLayoutMaintenanceFailure::NodeRead)?;
        let range = PhysicalByteRange::new(0, read.bytes().len() as u64)
            .map_err(|_| PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)?;
        let scope = PhysicalArtifactScope::btree_node(
            self.port.reader().store_identity(),
            record,
            self.family_code,
            range,
        );
        let (validation, _) = validate_btree_node(
            UntrustedPhysicalArtifact::from_bounded_bytes(read.bytes()),
            scope,
        );
        match validation {
            BTreeNodeIntegrityValidation::Intact(validated) => {
                let node = validated.node();
                if node.cells().iter().any(|cell| {
                    cell.key().len() != self.expected_shape.0
                        || (node.kind() == BTreeNodeKind::Leaf
                            && cell
                                .leaf_value()
                                .is_none_or(|value| value.len() != self.expected_shape.1))
                }) {
                    return Err(PhysicalLayoutMaintenanceFailure::InvalidFamilyCell);
                }
                Ok(node.clone())
            }
            BTreeNodeIntegrityValidation::Rejected(rejection) => {
                Err(PhysicalLayoutMaintenanceFailure::NodeIntegrity(rejection))
            }
        }
    }

    fn append_node(
        &self,
        node: &BTreeNodeV1,
    ) -> Result<PersistedRecordIdentity, PhysicalLayoutMaintenanceFailure> {
        let encoded = node
            .encode(self.maximum_bytes)
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        append_layout_record(
            self.runtime,
            LayoutAppendKind::BTreeNode(self.family),
            encoded,
            self.placement,
            self.deadline,
        )
        .map_err(PhysicalLayoutMaintenanceFailure::Append)
    }
}
