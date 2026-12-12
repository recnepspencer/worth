use super::{blob_gc::Reachability, checkpoint, declarations::Declarations, Home};
use crate::commit::{DbRoot, MAIN};
use crate::constraints::check_shape;
use crate::git::{CommitKind, CommitNode, DurabilityPolicy};
use crate::pages::{transplant, Pages};
use crate::rows::{
    Cell, ClusterSpec, RowKey, RowSpace, RowVersion, Scope, SystemCluster, PRESENCE,
};
use crate::{Error, Schema};
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_id::{CommitId, Derivation, Domain, HomeId};
use worth_store::{
    BackupArchive, BackupCut, BackupReceipt, BackupRequest, BlobId, RamDisk, RamMedia,
    RecoveryLimits, RootPin, Store, StoreConfig, VerifiedCheckpoint,
};
use worth_value::Value;

pub(super) struct PublishedCut {
    pub lsn: u64,
    pub pin: Arc<RootPin>,
    pub generation: u64,
    pub authority_floor: i64,
}

pub(super) fn durable_main(root: &DbRoot) -> Result<CommitId, Error> {
    if root.branches.values().any(|branch| {
        branch.durability == DurabilityPolicy::MemoryOnly
            || branch.gesture.is_some()
            || branch.gesture_of.is_some()
    }) {
        return Err(Error::SpeculativeBranches);
    }
    Ok(root
        .branches
        .get(&MAIN)
        .ok_or(Error::UnknownBranch(MAIN))?
        .head)
}

fn lineage(home: HomeId, deployment: [u8; 32]) -> [u8; 32] {
    Derivation::new(Domain::RecoveryLineage)
        .fixed(&home.to_bytes())
        .fixed(&deployment)
        .finish()
}

impl Home {
    pub fn backup(
        &self,
        dst: &mut BackupArchive,
        request: BackupRequest,
        release: [u8; 32],
    ) -> Result<BackupReceipt, Error> {
        self.pinned_inventory(true, |published, _, readers, (main, incarnation)| {
            let store = self.store();
            let cut = BackupCut {
                home: store.home(),
                lineage: lineage(store.home(), request.deployment),
                release,
                declarations: self.shared.declarations.binding.1,
                generation: published.generation,
                through: published.lsn,
                epoch: store.epoch().get(),
                incarnation,
                authority_floor: published.authority_floor,
                main: main.ok_or(Error::UnknownBranch(MAIN))?,
            };
            let mut parts = dst.begin(request)?;
            let top = transplant(
                store.pages(),
                published.pin.root(),
                &mut BTreeMap::new(),
                |body, links| Ok(parts.page(body, links)?),
            )?;
            for reader in readers {
                parts.blob(reader)?;
            }
            Ok(parts.finish(cut, top)?)
        })
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointReport {
    pub cut: BackupCut,
    pub pages: usize,
    pub blobs: usize,
    pub branches: usize,
    pub commits: usize,
    pub entries: u64,
    pub tags: u64,
    pub excluded_uploads: u64,
    pub excluded_finished: u64,
    pub attached_tickets: u64,
}

pub fn inspect_checkpoint(
    base: &VerifiedCheckpoint,
    home: HomeId,
    deployment: [u8; 32],
    release: [u8; 32],
    schema: &Schema,
    limits: RecoveryLimits,
) -> Result<CheckpointReport, Error> {
    let cut = base.receipt().cut;
    let declarations = Declarations::installed(schema)?;
    if cut.home != home
        || cut.lineage != lineage(home, deployment)
        || cut.release != release
        || cut.declarations != declarations.binding.1
    {
        return Err(Error::Schema("incompatible backup release"));
    }
    let (scratch, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home))?;
    let top = base.rehydrate(scratch.pages(), limits)?;
    let pages = Pages::inspection(scratch.pages().clone(), limits.max_entries);
    let (root, floor) = checkpoint::load(&pages, home, &[top], declarations)?
        .ok_or(Error::Corrupt("missing checkpoint"))?;
    let entries = pages.finish_inspection(limits.max_entries)?;
    if floor != cut.authority_floor
        || root.incarnation.get() != cut.incarnation
        || durable_main(&root)? != cut.main
    {
        return Err(Error::Corrupt("checkpoint cut mismatch"));
    }
    for (branch, derived) in root.derived.values().flat_map(|slot| slot.entries()) {
        if root.branches.get(branch).map(|reference| reference.head) != Some(derived.head()) {
            return Err(Error::Corrupt("derived branch head"));
        }
    }
    let reach = Reachability::backup(&root)?;
    if reach.retained.as_ref() != Some(base.blobs()) {
        return Err(Error::Corrupt("checkpoint retained blobs"));
    }
    root.home_rows.inspect_grants()?;
    rows(&root, &root.home_rows, Scope::Home, schema, None)?;
    let graph = &root.graph;
    if graph.by_id.len() != graph.by_ordinal.len() {
        return Err(Error::Corrupt("commit index count"));
    }
    let mut result = Ok(());
    graph.by_ordinal.visit(
        ..,
        |_| true,
        |ordinal, node| {
            if result.is_ok() {
                let retained = reach.seen.contains(&node.id).then_some(base.blobs());
                result = commit(&root, *ordinal, node, schema, retained);
            }
        },
    )?;
    result?;
    Ok(CheckpointReport {
        cut,
        pages: base.page_count(),
        blobs: base.blobs().len(),
        branches: root.branches.keys().count(),
        commits: graph.by_id.len(),
        entries,
        tags: reach.tags,
        excluded_uploads: reach.uploading,
        excluded_finished: reach.finished,
        attached_tickets: reach.attached,
    })
}

type Retained<'a> = Option<&'a BTreeMap<BlobId, u64>>;

fn commit(
    root: &DbRoot,
    ordinal: u64,
    node: &CommitNode,
    schema: &Schema,
    retained: Retained<'_>,
) -> Result<(), Error> {
    if ordinal != node.ordinal
        || root.graph.by_id.get(&node.id)?.map(|found| *found) != Some(ordinal)
        || (ordinal == 0) != node.parents.is_empty()
        || (ordinal == 0) != (node.kind == CommitKind::Root)
        || (ordinal == 0 && node.id != crate::git::commit_id(&[], 0, &[]))
        || root.graph.generation_after(&node.parents)? != node.generation
    {
        return Err(Error::Corrupt("commit coordinates"));
    }
    for parent in &node.parents {
        if root.commit(*parent)?.ordinal >= ordinal {
            return Err(Error::Corrupt("commit parent order"));
        }
    }
    for write in node.writes.load()?.iter() {
        key_scope(&write.key, Scope::Branch)?;
        if let Some(fields) = &write.after {
            cell(root, schema, &write.key, fields, retained)?;
        }
    }
    node.snapshot.indexes.check_slots(schema)?;
    rows(root, &node.snapshot.rows, Scope::Branch, schema, retained)
}

fn key_scope(key: &RowKey, scope: Scope) -> Result<(), Error> {
    if key.scope() != scope || ClusterSpec::of(key)?.tier.scope() != scope {
        return Err(Error::Corrupt("checkpoint row scope"));
    }
    Ok(())
}

fn system_cell(root: &DbRoot, key: &RowKey, fields: &Cell) -> Result<(), Error> {
    use crate::rows;
    let cluster = SystemCluster::of(key.cluster()).ok_or(Error::Corrupt("system cluster"))?;
    match cluster {
        SystemCluster::Directory => rows::DirectoryRow::decode(fields).map(|_| ()),
        SystemCluster::RelationOut | SystemCluster::RelationIn => match fields.as_ref() {
            [] | [Value::Entity(_)] => Ok(()),
            _ => Err(Error::Corrupt("relation half-edge")),
        },
        SystemCluster::Unique => rows::UniqueClaimRow::decode(fields)
            .map(|_| ())
            .ok_or(Error::Corrupt("unique claim")),
        SystemCluster::Names => crate::naming::Record::decode(fields).map(|_| ()),
        SystemCluster::NameHolders | SystemCluster::EdgeNames => {
            rows::NameHolderRow::decode(fields).map(|_| ())
        }
        SystemCluster::Schedules => {
            crate::time::Definition::decode(key.entity(), fields).map(|_| ())
        }
        SystemCluster::Frontiers => crate::time::Frontier::decode(fields).map(|_| ()),
        SystemCluster::Principals => rows::PrincipalRow::decode(fields).map(|_| ()),
        SystemCluster::HomeGrants => rows::GrantRow::decode(fields).map(|_| ()),
        SystemCluster::Approvals => rows::ApprovalRow::decode(fields).map(|_| ()),
        SystemCluster::BranchProtections => rows::BranchSharingRow::decode(fields).map(|_| ()),
        SystemCluster::Leases => rows::LeaseState::decode(key.entity(), fields).map(|_| ()),
        SystemCluster::Memberships | SystemCluster::SpentNonces | SystemCluster::LeaseExpiries => {
            if !fields.is_empty() {
                return Err(Error::Corrupt("nonempty marker row"));
            }
            Ok(())
        }
        SystemCluster::Effects if *key == crate::effects::effect_key(key.entity().slot()) => {
            let record = crate::effects::record::EffectRecord::decode(fields)?;
            if *key != crate::effects::effect_key(record.id()) {
                return Err(Error::Corrupt("effect ledger key"));
            }
            if record.dispatchable {
                crate::EffectRetry::load(&root.home_rows, record.policy_revision())?;
            }
            for projection in rows::EffectRow::decode(fields)?
                .projections()
                .into_iter()
                .flatten()
            {
                if root.home_rows.get(&projection)?.is_none() {
                    return Err(Error::Corrupt("missing effect projection"));
                }
            }
            Ok(())
        }
        SystemCluster::EffectPosture => {
            let posture = rows::EffectPosture::decode(fields)?;
            if *key != rows::posture_key() || posture.cell() != *fields {
                return Err(Error::Corrupt("effect posture"));
            }
            Ok(())
        }
        SystemCluster::EffectPolicy => {
            let slot = key.entity().slot();
            if *key != rows::policy_key(slot) {
                return Err(Error::Corrupt("effect policy key"));
            }
            let revision = if slot == 0 {
                let [Value::UInt(revision)] = fields.as_ref() else {
                    return Err(Error::Corrupt("effect policy revision"));
                };
                *revision
            } else {
                slot
            };
            crate::EffectRetry::load(&root.home_rows, revision).map(|_| ())
        }
        SystemCluster::EffectTurn => {
            if *key != rows::turn_key() {
                return Err(Error::Corrupt("effect turn key"));
            }
            super::due::decode_turn(fields).map(|_| ())
        }
        SystemCluster::EffectOperation => super::operation::check_owner(root, *key),
        SystemCluster::Effects
        | SystemCluster::EffectDead
        | SystemCluster::EffectDue
        | SystemCluster::EffectFlight
        | SystemCluster::EffectWait => {
            let id = if cluster == SystemCluster::EffectDead {
                key.entity().slot()
            } else {
                key.item().slot()
            };
            let ledger = root
                .home_rows
                .get(&crate::effects::effect_key(id))?
                .ok_or(Error::Corrupt("orphan effect projection"))?;
            if !fields.is_empty()
                || !rows::EffectRow::decode(ledger.cell())?
                    .projections()
                    .contains(&Some(*key))
            {
                return Err(Error::Corrupt("effect projection"));
            }
            Ok(())
        }
        SystemCluster::KeyedRuns => match key.aspect().get() {
            0 => rows::KeyedReceiptRow::decode(fields).map(|_| ()),
            1 => rows::RetentionRow::decode(fields).map(|_| ()),
            _ => Err(Error::Corrupt("keyed run aspect")),
        },
        SystemCluster::Records => match key.aspect().get() {
            0 => Ok(()),
            1 => rows::ReferenceMarkerRow::decode(fields).map(|_| ()),
            2 => rows::MergeReviewRow::decode(fields).map(|_| ()),
            _ => Err(Error::Corrupt("record aspect")),
        },
        SystemCluster::Memo | SystemCluster::Tags | SystemCluster::BlobCustody => Ok(()),
    }
}

fn cell(
    root: &DbRoot,
    schema: &Schema,
    key: &RowKey,
    fields: &Cell,
    retained: Retained<'_>,
) -> Result<(), Error> {
    if !key.bundled() {
        system_cell(root, key, fields)?;
    } else if key.aspect() != PRESENCE {
        check_shape(schema, key.entity(), key.aspect(), fields)?;
    } else if !fields.is_empty() {
        return Err(Error::Corrupt("nonempty presence row"));
    }
    if let Some(blobs) = retained {
        for field in fields.iter() {
            if let Value::Blob(blob) = field
                && blobs.get(&BlobId::from_bytes(blob.chunk_root())) != Some(&blob.length())
            {
                return Err(Error::Corrupt("missing snapshot blob"));
            }
        }
    }
    Ok(())
}

fn rows(
    root: &DbRoot,
    space: &RowSpace,
    scope: Scope,
    schema: &Schema,
    retained: Retained<'_>,
) -> Result<(), Error> {
    let mut result = Ok(());
    space.tree().visit(
        ..,
        |_| true,
        |key, row| {
            if result.is_err() {
                return;
            }
            result = key_scope(key, scope).and_then(|()| match row {
                RowVersion::Cell { cell: fields, .. } if !key.bundled() => {
                    cell(root, schema, key, fields, retained)
                }
                RowVersion::Bundle(bundle) if key.bundled() && *key == key.physical() => {
                    for (aspect, atom) in bundle.atoms() {
                        cell(
                            root,
                            schema,
                            &crate::rows::aspect_of(key, aspect),
                            atom.cell(),
                            retained,
                        )?;
                    }
                    Ok(())
                }
                RowVersion::Cell { .. } | RowVersion::Bundle(_) => {
                    Err(Error::Corrupt("checkpoint row representation"))
                }
            });
        },
    )?;
    result
}
