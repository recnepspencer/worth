use worth_store_physical_format::DurableArtifactFamilyId;
use worth_store_physical_format::PersistedRecordIdentity;

use crate::physical_runtime::{
    blob::catalog::PhysicalLayoutPagePort, AdmittedRecordPlacementPolicy, PhysicalMutationDeadline,
    ServingPhysicalRuntime,
};

use super::{
    editor::BTreeEdit, replacements::ChargedReplacementRecords, PhysicalLayoutMaintenanceFailure,
    TreeWriter,
};

pub(in crate::physical_runtime) struct InsertedLayoutTree<'runtime> {
    pub(super) family: DurableArtifactFamilyId,
    pub(super) source_root: Option<PersistedRecordIdentity>,
    pub(super) root: PersistedRecordIdentity,
    pub(super) replaced: ChargedReplacementRecords<'runtime>,
}

pub(in crate::physical_runtime) enum InsertionSource<'runtime> {
    Root(Option<PersistedRecordIdentity>),
    Continue(InsertedLayoutTree<'runtime>),
}

impl InsertedLayoutTree<'_> {
    pub(in crate::physical_runtime) const fn root(&self) -> PersistedRecordIdentity {
        self.root
    }
}

pub(in crate::physical_runtime) fn insert_registered_node<'runtime>(
    runtime: &'runtime ServingPhysicalRuntime,
    port: &PhysicalLayoutPagePort<'_>,
    family: DurableArtifactFamilyId,
    source: InsertionSource<'runtime>,
    key: Vec<u8>,
    value: Vec<u8>,
    placement: AdmittedRecordPlacementPolicy,
    deadline: PhysicalMutationDeadline,
) -> Result<InsertedLayoutTree<'runtime>, PhysicalLayoutMaintenanceFailure> {
    let cell = LayoutCellWrite {
        key,
        value,
        superseded: None,
    };
    write_registered_cell(runtime, port, family, source, cell, placement, deadline)
}

/// One leaf cell to write. `superseded` names the exact stale value the cell
/// may replace under its key; any other existing value is a conflict.
pub(in crate::physical_runtime) struct LayoutCellWrite {
    pub(in crate::physical_runtime) key: Vec<u8>,
    pub(in crate::physical_runtime) value: Vec<u8>,
    pub(in crate::physical_runtime) superseded: Option<Vec<u8>>,
}

pub(in crate::physical_runtime) fn write_registered_cell<'runtime>(
    runtime: &'runtime ServingPhysicalRuntime,
    port: &PhysicalLayoutPagePort<'_>,
    family: DurableArtifactFamilyId,
    source: InsertionSource<'runtime>,
    cell: LayoutCellWrite,
    placement: AdmittedRecordPlacementPolicy,
    deadline: PhysicalMutationDeadline,
) -> Result<InsertedLayoutTree<'runtime>, PhysicalLayoutMaintenanceFailure> {
    let LayoutCellWrite {
        key,
        value,
        superseded,
    } = cell;
    let registered = runtime
        .registered_btree_family(family)
        .map_err(|_| PhysicalLayoutMaintenanceFailure::UnregisteredFamily(family))?;
    if (key.len(), value.len()) != registered.cell_shape() {
        return Err(PhysicalLayoutMaintenanceFailure::InvalidFamilyCell);
    }
    let (source_root, root, mut replaced) = match source {
        InsertionSource::Root(root) => (root, root, ChargedReplacementRecords::admit(runtime)?),
        InsertionSource::Continue(prior) => {
            if prior.family != family || !prior.replaced.belongs_to(runtime) {
                return Err(PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged);
            }
            (prior.source_root, Some(prior.root), prior.replaced)
        }
    };
    // Continuation capacity belongs to this insertion: deny before even
    // unreachable COW appends, and retain its grant after writer scratch drops.
    replaced.prepare_insertion()?;
    let writer = TreeWriter::new(runtime, port, family, placement, deadline, 10)?;
    let (new_root, path) = BTreeEdit {
        family_code: writer.family_code,
        maximum_bytes: writer.maximum_bytes,
        superseded: superseded.as_deref(),
        read: &|record| writer.read_node(record),
        append: &mut |node| writer.append_node(node),
    }
    .insert(root, key, value)?;
    replaced.append_prepared(path);
    Ok(InsertedLayoutTree {
        family,
        source_root,
        root: new_root,
        replaced,
    })
}
