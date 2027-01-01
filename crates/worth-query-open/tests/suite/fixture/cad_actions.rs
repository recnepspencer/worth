//! Declared installed actions for the shared `Cad` test fixture.
//! Every action is statically installed with typed inputs; zero caller closures.

use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use worth_query_decl::lowering::{Reads, Transition, Writes, WritesField};
use worth_query_decl::{
    BoundedString, Counter, EntityRef, InlineBytes, ScopeKey, SpatialBox, WorthBinaryValue,
};
use worth_query_host::{Draft, Error};
use worth_query_ops::OpsDraftAdvancedExt;

use super::{
    part, text, Attached, Cad, Drafted, Drawing, Holds, Hole, Interlude, Mount, Order, Part,
    Region, Released, Supplier, TextKey, Unit, Vault, SCOPE,
};

/// Optional synchronization hooks provided to `Cad` homes for deterministic
/// concurrency and replay-avoidance tests (zero closures, pure atomics/gates).
#[derive(Clone)]
pub struct CadHooks {
    pub apply_batch_calls: Arc<AtomicUsize>,
    pub apply_batch_pause: Interlude,
    pub key_race_pause: Interlude,
    pub invoice_calls: Arc<AtomicUsize>,
    pub query_counts: Arc<Mutex<Vec<usize>>>,
    pub query_pause: Interlude,
    pub blob_attach_pause: Interlude,
    pub lapse_clock: Arc<Mutex<Option<Arc<worth_query_open::ManualClock>>>>,
    pub lapse_attempts: Arc<AtomicUsize>,
    pub step_hook: Arc<Mutex<Option<Box<dyn Fn(usize) + Send + Sync>>>>,
    pub step_attempts: Arc<AtomicUsize>,
    pub step_values: Arc<Mutex<Vec<i64>>>,
    pub expected_stamp: Arc<Mutex<Option<worth_query_host::Stamp>>>,
    pub vault_kms: Arc<Mutex<Option<Arc<worth_query_open::LocalKmsProvider>>>>,
}

impl Default for CadHooks {
    fn default() -> Self {
        Self {
            apply_batch_calls: Arc::default(),
            apply_batch_pause: Interlude::blocking(),
            key_race_pause: Interlude::blocking(),
            invoice_calls: Arc::default(),
            query_counts: Arc::default(),
            query_pause: Interlude::default(),
            blob_attach_pause: Interlude::blocking(),
            lapse_clock: Arc::default(),
            lapse_attempts: Arc::default(),
            step_hook: Arc::default(),
            step_attempts: Arc::default(),
            step_values: Arc::default(),
            expected_stamp: Arc::default(),
            vault_kms: Arc::default(),
        }
    }
}

impl CadHooks {
    pub fn arm_step(&self, f: impl Fn(usize) + Send + Sync + 'static) {
        self.step_attempts.store(0, Ordering::SeqCst);
        self.step_values.lock().unwrap().clear();
        *self.step_hook.lock().unwrap() = Some(Box::new(f));
    }

    pub fn fire_step(&self) -> usize {
        let attempt = self.step_attempts.fetch_add(1, Ordering::SeqCst) + 1;
        let hook = self.step_hook.lock().unwrap();
        if let Some(f) = hook.as_ref() {
            f(attempt);
        }
        attempt
    }
}

fn scope_of(raw: Option<u64>) -> ScopeKey {
    match raw {
        None => SCOPE,
        Some(0) => ScopeKey::DEFAULT,
        Some(n) => ScopeKey::__from_raw_storage(n),
    }
}

/// Declarative per-fixture operations executed inside an atomic `EditCad` / `ApplyBatch` transaction.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "cad.op")]
#[repr(u8)]
pub enum CadOp {
    InsertPart {
        scope: Option<u64>,
        name: BoundedString<64>,
        x: i64,
        y: i64,
        cost: Option<i64>,
        notes: Option<BoundedString<256>>,
    } = 1,
    InsertPartKeyed {
        scope: Option<u64>,
        key: BoundedString<64>,
        name: BoundedString<64>,
        x: i64,
        y: i64,
        cost: Option<i64>,
    } = 2,
    SetPartX {
        part: EntityRef<Part>,
        x: i64,
    } = 3,
    SetPartY {
        part: EntityRef<Part>,
        y: i64,
    } = 4,
    SetPartCost {
        part: EntityRef<Part>,
        cost: i64,
    } = 5,
    SetPartName {
        part: EntityRef<Part>,
        name: BoundedString<64>,
    } = 6,
    SetPartNotes {
        part: EntityRef<Part>,
        notes: BoundedString<256>,
    } = 7,
    AddPartRevisions {
        part: EntityRef<Part>,
        delta: i64,
    } = 8,
    MovePartScope {
        part: EntityRef<Part>,
        scope: u64,
    } = 9,
    DeletePart {
        part: EntityRef<Part>,
    } = 10,
    InsertHole {
        scope: Option<u64>,
        part: EntityRef<Part>,
        slot: u16,
        depth: i64,
    } = 11,
    SetHoleDepth {
        hole: EntityRef<Hole>,
        depth: i64,
    } = 12,
    DeleteHole {
        hole: EntityRef<Hole>,
    } = 13,
    InsertVault {
        scope: Option<u64>,
        label: BoundedString<32>,
    } = 14,
    DeleteVault {
        vault: EntityRef<Vault>,
    } = 15,
    InsertRegion {
        scope: Option<u64>,
        name: BoundedString<32>,
        area: SpatialBox<2>,
        tags: BTreeSet<BoundedString<16>>,
    } = 16,
    SetRegionArea {
        region: EntityRef<Region>,
        area: SpatialBox<2>,
    } = 17,
    SetRegionTags {
        region: EntityRef<Region>,
        tags: BTreeSet<BoundedString<16>>,
    } = 18,
    DeleteRegion {
        region: EntityRef<Region>,
    } = 19,
    InsertMount {
        scope: Option<u64>,
        label: BoundedString<16>,
    } = 20,
    DeleteMount {
        mount: EntityRef<Mount>,
    } = 21,
    InsertSupplier {
        name: BoundedString<32>,
    } = 22,
    DeleteSupplier {
        supplier: EntityRef<Supplier>,
    } = 23,
    InsertOrder {
        scope: Option<u64>,
        supplier: EntityRef<Supplier>,
    } = 24,
    DeleteOrder {
        order: EntityRef<Order>,
    } = 25,
    RelateHolds {
        part: EntityRef<Part>,
        mount: EntityRef<Mount>,
    } = 26,
    UnrelateHolds {
        part: EntityRef<Part>,
        mount: EntityRef<Mount>,
    } = 27,
    RelateAttached {
        from: EntityRef<Part>,
        to: EntityRef<Part>,
    } = 28,
    UnrelateAttached {
        from: EntityRef<Part>,
        to: EntityRef<Part>,
    } = 29,
    SetDrafted {
        part: EntityRef<Part>,
        by: BoundedString<16>,
    } = 30,
    SetReleased {
        part: EntityRef<Part>,
        lot: i64,
    } = 31,
    PutUnit {
        code: BoundedString<8>,
        per_metre: i64,
        supplier: Option<BoundedString<16>>,
    } = 32,
    DeleteUnit {
        code: BoundedString<8>,
    } = 33,
    SetSummary {
        text: BoundedString<64>,
    } = 34,
    ExpectPartX {
        part: EntityRef<Part>,
        expected: i64,
    } = 35,
    SetPartFieldByLastPart {
        x: i64,
    } = 36,
    InsertHoleForLastPart {
        slot: u16,
        depth: i64,
    } = 37,
    RelateHoldsLast {
        mount: EntityRef<Mount>,
    } = 38,
    InsertMountHeldByLast {
        label: BoundedString<16>,
    } = 39,
    RelateAttachedLastToLastTwo = 40,
    SetDraftedLast {
        by: BoundedString<16>,
    } = 41,
    SetReleasedLast {
        lot: i64,
    } = 42,
    SetVaultLabel {
        vault: EntityRef<Vault>,
        label: BoundedString<32>,
    } = 43,
    AttachVaultBlob {
        vault: EntityRef<Vault>,
        staged: InlineBytes<128>,
    } = 44,
    InsertVaultWithBlob {
        scope: Option<u64>,
        label: BoundedString<32>,
        staged: InlineBytes<128>,
    } = 45,
    SetVaultDrawing {
        vault: EntityRef<Vault>,
        drawing: Option<worth_query_decl::BlobField<Drawing>>,
    } = 46,
    InsertVaultWithDrawing {
        scope: Option<u64>,
        label: BoundedString<32>,
        drawing: Option<worth_query_decl::BlobField<Drawing>>,
    } = 47,
    MoveVaultScope {
        vault: EntityRef<Vault>,
        scope: u64,
    } = 48,
    Pause = 49,
    PauseFirstAttempt = 50,
    ReadPartX {
        part: EntityRef<Part>,
    } = 51,
    UndoGroup {
        group: u64,
    } = 52,
    InsertPartWithRevisions {
        scope: Option<u64>,
        name: BoundedString<64>,
        revisions: i64,
    } = 53,
    SetPartRevisions {
        part: EntityRef<Part>,
        total: i64,
    } = 54,
    ClearDrafted {
        part: EntityRef<Part>,
    } = 55,
    InsertOrderForLastSupplier = 56,
    ReparentHole {
        hole: EntityRef<Hole>,
        to: EntityRef<Part>,
    } = 57,
    FireStep = 58,
    ReadPartY {
        part: EntityRef<Part>,
    } = 59,
    ReadPartYThenRefuseAfterStep {
        part: EntityRef<Part>,
        fallback: worth_query_decl::EntityId,
    } = 60,
    ExpectPartCost {
        part: EntityRef<Part>,
        expected: Option<i64>,
    } = 61,
    RequireHookStamp {
        entity: worth_query_decl::EntityId,
    } = 62,
    SealVaultPinWithKms {
        vault: EntityRef<Vault>,
        pin: BoundedString<32>,
    } = 63,
    RotateVaultPinWithKms {
        vault: EntityRef<Vault>,
        version: u32,
    } = 64,
    ClearVaultPin {
        vault: EntityRef<Vault>,
    } = 65,
}

#[derive(Clone, Debug, Default, WorthBinaryValue)]
#[worth(name = "cad.ops")]
pub struct CadOps {
    pub ops: Vec<CadOp>,
}

/// Entities inserted during an [`EditCad`] batch, in insertion order.
#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.cad_result",version=1,life=owner)]
pub struct CadResult {
    pub parts: worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
    pub holes: worth_query_decl::BoundedVec<EntityRef<Hole>, 4096>,
    pub vaults: worth_query_decl::BoundedVec<EntityRef<Vault>, 4096>,
    pub regions: worth_query_decl::BoundedVec<EntityRef<Region>, 4096>,
    pub mounts: worth_query_decl::BoundedVec<EntityRef<Mount>, 4096>,
    pub suppliers: worth_query_decl::BoundedVec<EntityRef<Supplier>, 4096>,
    pub orders: worth_query_decl::BoundedVec<EntityRef<Order>, 4096>,
}

#[worth_query_host::action(
    name = "cad.edit",
    writes(
        Part, Hole, Vault, Region, Mount, Supplier, Order, Drafted, Released, Unit, Attached, Holds
    ),
    with = CadHooks
)]
pub fn edit_cad(
    d: &mut Draft<'_, Cad, EditCad>,
    hooks: &CadHooks,
    batch: CadOps,
) -> Result<CadResult, Error> {
    let attempt = hooks.apply_batch_calls.fetch_add(1, Ordering::SeqCst);
    let mut out = CadResult::default();
    for op in batch.ops {
        match op {
            CadOp::InsertPart {
                scope,
                name,
                x,
                y,
                cost,
                notes,
            } => {
                let mut row = part(name.as_str(), x, y);
                if let Some(c) = cost {
                    row.cost = c;
                }
                if let Some(n) = notes {
                    row.notes = n;
                }
                out.parts
                    .try_push(d.in_scope(scope_of(scope)).insert(row)?)?;
            }
            CadOp::InsertPartKeyed {
                scope,
                key,
                name,
                x,
                y,
                cost,
            } => {
                let mut row = part(name.as_str(), x, y);
                if let Some(c) = cost {
                    row.cost = c;
                }
                let id = d
                    .in_scope(scope_of(scope))
                    .insert_keyed(&TextKey(key), row)?;
                out.parts.try_push(id)?;
            }
            CadOp::SetPartX { part, x } => d.set(part, Part::X, x)?,
            CadOp::SetPartY { part, y } => d.set(part, Part::Y, y)?,
            CadOp::SetPartCost { part, cost } => d.set(part, Part::COST, cost)?,
            CadOp::SetPartName { part, name } => d.set(part, Part::NAME, name)?,
            CadOp::SetPartNotes { part, notes } => d.set(part, Part::NOTES, notes)?,
            CadOp::AddPartRevisions { part, delta } => d.add(part, Part::REVISIONS, delta)?,
            CadOp::MovePartScope { part, scope } => d.move_scope(part, scope_of(Some(scope)))?,
            CadOp::DeletePart { part } => d.delete(part)?,
            CadOp::InsertHole {
                scope,
                part,
                slot,
                depth,
            } => {
                let id = d
                    .in_scope(scope_of(scope))
                    .insert_owned(part, Hole { slot, depth })?;
                out.holes.try_push(id)?;
            }
            CadOp::SetHoleDepth { hole, depth } => d.set(hole, Hole::DEPTH, depth)?,
            CadOp::DeleteHole { hole } => d.delete(hole)?,
            CadOp::InsertVault { scope, label } => {
                let id = d.in_scope(scope_of(scope)).insert(Vault {
                    label,
                    pin: None,
                    drawing: None,
                })?;
                out.vaults.try_push(id)?;
            }
            CadOp::SetVaultLabel { vault, label } => d.set(vault, Vault::LABEL, label)?,
            CadOp::DeleteVault { vault } => d.delete(vault)?,
            CadOp::AttachVaultBlob { vault, staged } => {
                let id: worth_query_host::StagedBlobId =
                    worth_query_decl::lowering::decode_admitted(
                        staged.as_bytes(),
                        worth_query_decl::lowering::DecodeBudget::STORED,
                    )?;
                d.attach_blob(vault, Vault::DRAWING, id)?;
            }
            CadOp::InsertVaultWithBlob {
                scope,
                label,
                staged,
            } => {
                let id: worth_query_host::StagedBlobId =
                    worth_query_decl::lowering::decode_admitted(
                        staged.as_bytes(),
                        worth_query_decl::lowering::DecodeBudget::STORED,
                    )?;
                let vault = d.in_scope(scope_of(scope)).insert(Vault {
                    label,
                    pin: None,
                    drawing: None,
                })?;
                d.attach_blob(vault, Vault::DRAWING, id)?;
                out.vaults.try_push(vault)?;
            }
            CadOp::SetVaultDrawing { vault, drawing } => d.set(vault, Vault::DRAWING, drawing)?,
            CadOp::InsertVaultWithDrawing {
                scope,
                label,
                drawing,
            } => {
                let vault = d.in_scope(scope_of(scope)).insert(Vault {
                    label,
                    pin: None,
                    drawing,
                })?;
                out.vaults.try_push(vault)?;
            }
            CadOp::MoveVaultScope { vault, scope } => {
                d.move_scope(vault, scope_of(Some(scope)))?;
            }
            CadOp::Pause => {
                hooks.apply_batch_pause.pause();
            }
            CadOp::PauseFirstAttempt => {
                if attempt == 0 {
                    hooks.apply_batch_pause.pause();
                }
            }
            CadOp::ReadPartX { part } => {
                let _ = d.get_row(part)?.map(|r| r.x);
            }
            CadOp::UndoGroup { group } => {
                worth_query_ops::OpsDraftAdvancedExt::undo_group(d, group);
            }
            CadOp::InsertRegion {
                scope,
                name,
                area,
                tags,
            } => {
                let id = d
                    .in_scope(scope_of(scope))
                    .insert(Region { name, area, tags })?;
                out.regions.try_push(id)?;
            }
            CadOp::SetRegionArea { region, area } => d.set(region, Region::AREA, area)?,
            CadOp::SetRegionTags { region, tags } => d.set(region, Region::TAGS, tags)?,
            CadOp::DeleteRegion { region } => d.delete(region)?,
            CadOp::InsertMount { scope, label } => {
                let id = d.in_scope(scope_of(scope)).insert(Mount { label })?;
                out.mounts.try_push(id)?;
            }
            CadOp::DeleteMount { mount } => d.delete(mount)?,
            CadOp::InsertSupplier { name } => {
                out.suppliers.try_push(d.insert(Supplier { name })?)?;
            }
            CadOp::DeleteSupplier { supplier } => d.delete(supplier)?,
            CadOp::InsertOrder { scope, supplier } => {
                let id = d.in_scope(scope_of(scope)).insert(Order { supplier })?;
                out.orders.try_push(id)?;
            }
            CadOp::DeleteOrder { order } => d.delete(order)?,
            CadOp::RelateHolds { part, mount } => d.relate::<Holds>(part, mount)?,
            CadOp::UnrelateHolds { part, mount } => d.unrelate::<Holds>(part, mount)?,
            CadOp::RelateAttached { from, to } => d.relate::<Attached>(from, to)?,
            CadOp::UnrelateAttached { from, to } => d.unrelate::<Attached>(from, to)?,
            CadOp::SetDrafted { part, by } => d.set_aspect(part, Some(Drafted { by }))?,
            CadOp::SetReleased { part, lot } => d.set_aspect(part, Some(Released { lot }))?,
            CadOp::PutUnit {
                code,
                per_metre,
                supplier,
            } => d.put_record(Unit {
                code,
                per_metre,
                supplier,
            })?,
            CadOp::DeleteUnit { code } => d.delete_record::<Unit>(&code)?,
            CadOp::SetSummary { text } => {
                d.summary(text.as_str());
            }
            CadOp::ExpectPartX { part, expected } => {
                d.expect_field(part, Part::X, Some(expected))?;
            }
            CadOp::SetPartFieldByLastPart { x } => {
                let p = *out.parts.last().expect("prior part");
                d.set(p, Part::X, x)?;
            }
            CadOp::InsertHoleForLastPart { slot, depth } => {
                let p = *out.parts.last().expect("prior part");
                out.holes
                    .try_push(d.insert_owned(p, Hole { slot, depth })?)?;
            }
            CadOp::RelateHoldsLast { mount } => {
                let p = *out.parts.last().expect("prior part");
                d.relate::<Holds>(p, mount)?;
            }
            CadOp::InsertMountHeldByLast { label } => {
                let p = *out.parts.last().expect("prior part");
                let m = d.insert(Mount { label })?;
                d.relate::<Holds>(p, m)?;
                out.mounts.try_push(m)?;
            }
            CadOp::RelateAttachedLastToLastTwo => {
                let n = out.parts.len();
                d.relate::<Attached>(out.parts[n - 2], out.parts[n - 1])?;
            }
            CadOp::SetDraftedLast { by } => {
                let p = *out.parts.last().expect("prior part");
                d.set_aspect(p, Some(Drafted { by }))?;
            }
            CadOp::SetReleasedLast { lot } => {
                let p = *out.parts.last().expect("prior part");
                d.set_aspect(p, Some(Released { lot }))?;
            }
            CadOp::InsertPartWithRevisions {
                scope,
                name,
                revisions,
            } => {
                let mut row = part(name.as_str(), 0, 0);
                row.revisions = Counter::new(revisions);
                out.parts
                    .try_push(d.in_scope(scope_of(scope)).insert(row)?)?;
            }
            CadOp::SetPartRevisions { part, total } => {
                d.set(part, Part::REVISIONS, Counter::new(total))?;
            }
            CadOp::ClearDrafted { part } => d.set_aspect::<Drafted>(part, None)?,
            CadOp::InsertOrderForLastSupplier => {
                let supplier = *out.suppliers.last().expect("prior supplier");
                out.orders.try_push(d.insert(Order { supplier })?)?;
            }
            CadOp::ReparentHole { hole, to } => d.reparent(hole, to)?,
            CadOp::FireStep => {
                hooks.fire_step();
            }
            CadOp::ReadPartY { part } => {
                let _ = d.get_row(part)?.map(|row| row.y);
            }
            CadOp::ReadPartYThenRefuseAfterStep { part, fallback } => {
                let seen = d.get_row(part)?;
                hooks.fire_step();
                let id = if seen.as_ref().unwrap().y == 0 {
                    part.id()
                } else {
                    fallback
                };
                return Err(Error::not_found_entity(id));
            }
            CadOp::ExpectPartCost { part, expected } => {
                d.expect_field(part, Part::COST, expected)?;
            }
            CadOp::RequireHookStamp { entity } => {
                let stamp = *hooks.expected_stamp.lock().unwrap();
                d.require(worth_query_host::Precondition::Stamp { entity, stamp })?;
            }
            CadOp::SealVaultPinWithKms { vault, pin } => {
                let kms = worth_query_host::KmsScope::new("cad.vault").unwrap();
                let guard = hooks.vault_kms.lock().unwrap();
                if let Some(keys) = guard.as_ref() {
                    d.seal(vault, Vault::PIN, &pin, (keys.as_ref(), &kms))?;
                } else {
                    let keys = worth_query_open::LocalKmsProvider::from_master_key([9; 32]);
                    d.seal(vault, Vault::PIN, &pin, (&keys, &kms))?;
                }
            }
            CadOp::RotateVaultPinWithKms { vault, version } => {
                let kms = worth_query_host::KmsScope::new("cad.vault").unwrap();
                let guard = hooks.vault_kms.lock().unwrap();
                let keys = guard.as_ref().expect("vault_kms configured");
                let rotated = d.rotate(
                    vault,
                    Vault::PIN,
                    (keys.as_ref(), &kms),
                    worth_query_host::KeyVersion::new(version),
                )?;
                assert!(rotated);
            }
            CadOp::ClearVaultPin { vault } => d.set(vault, Vault::PIN, None)?,
        }
    }
    Ok(out)
}

#[worth_query_host::action(name = "cad.insert_part", writes(Part))]
pub fn insert_part(
    d: &mut Draft<'_, Cad, InsertPart>,
    scope: Option<u64>,
    name: BoundedString<64>,
    x: i64,
    y: i64,
) -> Result<EntityRef<Part>, Error> {
    d.in_scope(scope_of(scope))
        .insert(part(name.as_str(), x, y))
}

#[worth_query_host::action(name = "cad.insert_part_keyed", writes(Part), with = CadHooks)]
pub fn insert_part_keyed(
    d: &mut Draft<'_, Cad, InsertPartKeyed>,
    hooks: &CadHooks,
    scope: Option<u64>,
    key: BoundedString<64>,
    name: BoundedString<64>,
    x: i64,
    y: i64,
    pause: bool,
) -> Result<EntityRef<Part>, Error> {
    let row = d
        .in_scope(scope_of(scope))
        .insert_keyed(&TextKey(key), part(name.as_str(), x, y))?;
    if pause {
        hooks.key_race_pause.pause();
    }
    Ok(row)
}

#[worth_query_host::action(name = "cad.set_part_x", writes(Part::X))]
pub fn set_part_x(
    d: &mut Draft<'_, Cad, SetPartX>,
    part: EntityRef<Part>,
    x: i64,
) -> Result<(), Error> {
    d.set(part, Part::X, x)
}

#[worth_query_host::action(name = "cad.set_part_y", writes(Part::Y))]
pub fn set_part_y(
    d: &mut Draft<'_, Cad, SetPartY>,
    part: EntityRef<Part>,
    y: i64,
) -> Result<(), Error> {
    d.set(part, Part::Y, y)
}

#[worth_query_host::action(name = "cad.set_part_cost", writes(Part::COST))]
pub fn set_part_cost(
    d: &mut Draft<'_, Cad, SetPartCost>,
    part: EntityRef<Part>,
    cost: i64,
) -> Result<(), Error> {
    d.set(part, Part::COST, cost)
}

#[worth_query_host::action(name = "cad.delete_part", writes(Part))]
pub fn delete_part(d: &mut Draft<'_, Cad, DeletePart>, part: EntityRef<Part>) -> Result<(), Error> {
    d.delete(part)
}

#[worth_query_host::action(name = "cad.insert_vault_secret", writes(Vault))]
pub fn insert_vault_secret(
    d: &mut Draft<'_, Cad, InsertVaultSecret>,
    scope: Option<u64>,
    label: BoundedString<32>,
    pin: Option<BoundedString<32>>,
    staged_drawing: Option<InlineBytes<128>>,
) -> Result<EntityRef<Vault>, Error> {
    let vault = d.in_scope(scope_of(scope)).insert(Vault {
        label,
        pin: None,
        drawing: None,
    })?;
    if let Some(secret) = pin {
        let keys = worth_query_open::LocalKmsProvider::from_master_key([5; 32]);
        let kms = worth_query_host::KmsScope::new("cad").unwrap();
        d.seal(vault, Vault::PIN, &secret, (&keys, &kms))?;
    }
    if let Some(bytes) = staged_drawing {
        let id: worth_query_host::StagedBlobId = worth_query_decl::lowering::decode_admitted(
            bytes.as_bytes(),
            worth_query_decl::lowering::DecodeBudget::STORED,
        )?;
        d.attach_blob(vault, Vault::DRAWING, id)?;
    }
    Ok(vault)
}

#[worth_query_host::action(name = "cad.set_vault_pin", writes(Vault::PIN))]
pub fn set_vault_pin(
    d: &mut Draft<'_, Cad, SetVaultPin>,
    vault: EntityRef<Vault>,
    pin: Option<BoundedString<32>>,
) -> Result<(), Error> {
    match pin {
        Some(secret) => {
            let keys = worth_query_open::LocalKmsProvider::from_master_key([5; 32]);
            let kms = worth_query_host::KmsScope::new("cad").unwrap();
            d.seal(vault, Vault::PIN, &secret, (&keys, &kms))
        }
        None => d.set(vault, Vault::PIN, None),
    }
}

#[worth_query_host::action(
    name = "cad.attach_vault_blob",
    subject = vault,
    writes(Vault::DRAWING),
    with = CadHooks
)]
pub fn attach_vault_blob(
    d: &mut Draft<'_, Cad, AttachVaultBlob>,
    hooks: &CadHooks,
    vault: EntityRef<Vault>,
    staged: InlineBytes<128>,
    pause: bool,
) -> Result<(), Error> {
    let id: worth_query_host::StagedBlobId = worth_query_decl::lowering::decode_admitted(
        staged.as_bytes(),
        worth_query_decl::lowering::DecodeBudget::STORED,
    )?;
    d.attach_blob(vault, Vault::DRAWING, id)?;
    if pause {
        hooks.blob_attach_pause.pause();
    }
    Ok(())
}

#[worth_query_host::action(name = "cad.set_vault_drawing", subject = vault, writes(Vault::DRAWING))]
pub fn set_vault_drawing(
    d: &mut Draft<'_, Cad, SetVaultDrawing>,
    vault: EntityRef<Vault>,
    drawing: Option<worth_query_decl::BlobField<Drawing>>,
) -> Result<(), Error> {
    d.set(vault, Vault::DRAWING, drawing)
}

/// Retags a region: a pure action, so a gesture may run it.
#[worth_query_host::action(name = "cad.retag", subject = region, writes(Region))]
pub fn retag(
    d: &mut Draft<'_, Cad, Retag>,
    region: EntityRef<Region>,
    tags: Option<BTreeSet<BoundedString<16>>>,
) -> Result<EntityRef<Region>, Error> {
    if let Some(tags) = tags {
        d.set(region, Region::TAGS, tags)?;
    }
    Ok(region)
}

#[worth_query_host::action(
    name = "cad.query_parts_at_x",
    writes(Part),
    with = CadHooks
)]
pub fn query_parts_at_x(
    d: &mut Draft<'_, Cad, QueryPartsAtX>,
    hooks: &CadHooks,
    x: i64,
    pause_first: bool,
    mark: bool,
) -> Result<(), Error> {
    let first = hooks.query_counts.lock().unwrap().is_empty();
    let count = d.query(super::PartsAtX { x })?.rows().len();
    hooks.query_counts.lock().unwrap().push(count);
    if pause_first && first {
        hooks.query_pause.pause();
        if let Some(clock) = hooks.lapse_clock.lock().unwrap().as_ref() {
            clock.advance(std::time::Duration::from_secs(10)).unwrap();
        }
    }
    if mark {
        d.insert(part("mark", 99, 0))?;
    }
    Ok(())
}

/// Bills a part: an external effect behind a single-use step-up.
#[worth_query_host::action(
    name = "cad.invoice",
    subject = part,
    writes(Part),
    effect = external,
    fresh_auth(max_age_secs = 60, single_use),
    with = CadHooks
)]
pub fn invoice(
    d: &mut Draft<'_, Cad, Invoice>,
    hooks: &CadHooks,
    part: EntityRef<Part>,
    set_x: Option<i64>,
    set_cost: Option<i64>,
) -> Result<(), Error> {
    hooks.invoice_calls.fetch_add(1, Ordering::SeqCst);
    if let Some(x) = set_x {
        d.set(part, Part::X, x)?;
    }
    if let Some(cost) = set_cost {
        d.set(part, Part::COST, cost)?;
    }
    Ok(())
}

/// Reviewed-basis action for `Cad`.
#[worth_query_host::action(
    name = "cad.apply_batch",
    writes(Part),
    basis = reviewed,
    with = CadHooks
)]
pub fn apply_batch(
    d: &mut Draft<'_, Cad, ApplyBatch>,
    hooks: &CadHooks,
    summary: Option<BoundedString<64>>,
    insert_name: Option<BoundedString<64>>,
    insert_x: Option<i64>,
    insert_y: Option<i64>,
    set_part: Option<EntityRef<Part>>,
    set_x: Option<i64>,
    set_y: Option<i64>,
    pause: bool,
    panic_if_ran: bool,
) -> Result<Option<EntityRef<Part>>, Error> {
    if panic_if_ran {
        panic!("unexpected ApplyBatch execution");
    }
    hooks.apply_batch_calls.fetch_add(1, Ordering::SeqCst);
    if let Some(s) = summary {
        d.summary(s.as_str());
    }
    if let Some(p) = set_part {
        if let Some(y) = set_y {
            d.set(p, Part::Y, y)?;
        }
        if let Some(x) = set_x {
            d.set(p, Part::X, x)?;
        }
    }
    hooks.fire_step();
    if pause {
        hooks.apply_batch_pause.pause();
    }
    let inserted = match insert_name {
        Some(name) => Some(d.insert(part(
            name.as_str(),
            insert_x.unwrap_or(0),
            insert_y.unwrap_or(2),
        ))?),
        None => None,
    };
    Ok(inserted)
}

impl ApplyBatch {
    pub fn empty() -> Self {
        Self {
            summary: None,
            insert_name: None,
            insert_x: None,
            insert_y: None,
            set_part: None,
            set_x: None,
            set_y: None,
            pause: false,
            panic_if_ran: false,
        }
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "cad.stray_op")]
#[repr(u8)]
pub enum StrayOp {
    InsertPart = 1,
    SetPartX(EntityRef<Part>, i64) = 2,
    InsertSupplier = 3,
    OrderedError { row: EntityRef<Part>, catch: bool } = 4,
    OrderedPanic(EntityRef<Part>) = 5,
}

/// Retags a region, with a hand-written bound past its declaration: a
/// write the derive would never have admitted compiles, and the run-time
/// confinement behind the bound refuses it.
#[worth_query_host::action(name = "cad.stray", writes(Region))]
pub fn stray(d: &mut Draft<'_, Cad, Stray>, op: StrayOp) -> Result<(), Error> {
    match op {
        StrayOp::InsertPart => {
            d.insert(part("stray", 1, 2))?;
            Ok(())
        }
        StrayOp::SetPartX(row, x) => d.set(row, Part::X, x),
        StrayOp::InsertSupplier => {
            d.insert(Supplier {
                name: text("stray"),
            })?;
            Ok(())
        }
        StrayOp::OrderedError { row, catch } => {
            let result = d.edit_ordered(
                &[()],
                |_, _| Ok(()),
                |s, ()| {
                    s.set(row, Part::X, 9)?;
                    if catch {
                        return Err(Error::not_found_entity(row.id()));
                    }
                    Ok(())
                },
            );
            if catch {
                assert!(result.is_err());
                Ok(())
            } else {
                result
            }
        }
        StrayOp::OrderedPanic(row) => {
            let result = catch_unwind(AssertUnwindSafe(|| {
                d.edit_ordered(
                    &[5, 6],
                    |_, &x| Ok(x),
                    |stage, x| {
                        stage.set(row, Part::X, x)?;
                        assert_ne!(x, 6, "stage stopped");
                        Ok::<_, Error>(())
                    },
                )
            }));
            assert!(result.is_err());
            Ok(())
        }
    }
}

impl Reads<Part> for Stray {}
impl Writes<Part> for Stray {}
impl<const F: u16> WritesField<Part, F> for Stray {}
impl Reads<Supplier> for Stray {}
impl Writes<Supplier> for Stray {}

#[worth_query_host::action(name = "cad.ordered_keyed_parts", writes(Part))]
pub fn ordered_keyed_parts(
    d: &mut Draft<'_, Cad, OrderedKeyedParts>,
    xs: InlineBytes<64>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Part>, 65536>, Error> {
    let mut rows = Vec::new();
    let vals: Vec<i64> = xs.as_bytes().iter().map(|b| i64::from(*b)).collect();
    d.edit_ordered(
        &vals,
        |_, x| Ok::<_, Error>(*x),
        |stage, x| {
            let key = format!("bolt{x}");
            rows.push(stage.insert_keyed(&TextKey::new(&key), part(&key, x, 0))?);
            Ok(())
        },
    )?;
    Ok(worth_query_decl::BoundedVec::new(rows)?)
}

/// Application refusal for `FilePart`.
#[derive(Debug)]
pub enum Filing {
    Duplicate,
    Refused(Error),
}

impl From<Error> for Filing {
    fn from(error: Error) -> Self {
        Self::Refused(error)
    }
}

#[worth_query_host::action(name = "cad.file_part", writes(Part))]
pub fn file_part(
    d: &mut Draft<'_, Cad, FilePart>,
    name: BoundedString<64>,
    reject_duplicate: bool,
) -> Result<EntityRef<Part>, Filing> {
    let row = d.insert(part(name.as_str(), 1, 1))?;
    if reject_duplicate {
        return Err(Filing::Duplicate);
    }
    Ok(row)
}

#[worth_query_host::action(
    name = "cad.lapse_attach",
    writes(Part, Attached),
    with = CadHooks
)]
pub fn lapse_attach(
    d: &mut Draft<'_, Cad, LapseAttach>,
    hooks: &CadHooks,
    target: EntityRef<Part>,
) -> Result<(), Error> {
    hooks.lapse_attempts.fetch_add(1, Ordering::SeqCst);
    let mark = d.insert(part("mark", 99, 0))?;
    d.relate::<Attached>(mark, target)?;
    if let Some(clock) = hooks.lapse_clock.lock().unwrap().as_ref() {
        clock.advance(std::time::Duration::from_secs(10)).unwrap();
    }
    Ok(())
}

#[worth_query_host::action(ephemeral,
    name = "cad.lapse_read_row",
    writes(Part),
    with = CadHooks
)]
pub fn lapse_read_row(
    d: &mut Draft<'_, Cad, LapseReadRow>,
    hooks: &CadHooks,
    target: EntityRef<Part>,
) -> Result<bool, Error> {
    let attempt = hooks.lapse_attempts.fetch_add(1, Ordering::SeqCst) + 1;
    let seen = d.get_row(target)?.is_some();
    if attempt == 1
        && let Some(clock) = hooks.lapse_clock.lock().unwrap().as_ref()
    {
        clock.advance(std::time::Duration::from_secs(10)).unwrap();
    }
    d.insert(part("mark", 99, 0))?;
    Ok(seen)
}

#[worth_query_host::transition]
pub fn migrate_part(
    w: &mut Draft<'_, Cad, Transition>,
    name: BoundedString<64>,
    x: i64,
    y: i64,
) -> Result<EntityRef<Part>, Error> {
    w.insert(part(name.as_str(), x, y))
}

#[worth_query_host::transition]
pub fn set_part_x_transition(
    w: &mut Draft<'_, Cad, Transition>,
    part: EntityRef<Part>,
    x: i64,
) -> Result<(), Error> {
    w.set(part, Part::X, x)
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "cad.home_op")]
#[repr(u8)]
pub enum CadHomeOp {
    BumpUnit {
        code: BoundedString<8>,
    } = 1,
    ReadUnitAndInsertPart {
        code: BoundedString<8>,
    } = 2,
    ReadUnitOnly {
        code: BoundedString<8>,
    } = 3,
    SpendNonce {
        space: BoundedString<32>,
        nonce: InlineBytes<32>,
        fire_step: bool,
    } = 4,
    CheckNonceAndInsertPart {
        space: BoundedString<32>,
        nonce: InlineBytes<32>,
    } = 5,
    InsertPartAndSpendNonce {
        space: BoundedString<32>,
        nonce: InlineBytes<32>,
    } = 6,
    ReadUnitAndSpendNonce {
        code: BoundedString<8>,
        space: BoundedString<32>,
    } = 7,
    PutUnitThenStep {
        code: BoundedString<8>,
        per_metre: i64,
    } = 8,
    PanicIfRan = 9,
}

#[worth_query_host::action(
    name = "cad.home_op_action",
    writes(Part, Unit),
    with = CadHooks
)]
pub fn run_home_op(
    w: &mut Draft<'_, Cad, RunHomeOp>,
    hooks: &CadHooks,
    op: CadHomeOp,
) -> Result<Option<()>, Error> {
    match op {
        CadHomeOp::BumpUnit { code } => {
            let now = w.record::<Unit>(&code)?.expect("seeded");
            w.put_record(Unit {
                code,
                per_metre: now.per_metre + 1,
                supplier: Some(text("acme")),
            })?;
            Ok(Some(()))
        }
        CadHomeOp::ReadUnitAndInsertPart { code } => {
            let now = w.record::<Unit>(&code)?.expect("seeded");
            hooks.fire_step();
            hooks.step_values.lock().unwrap().push(now.per_metre);
            w.insert(part("bolt", now.per_metre, 0))?;
            Ok(Some(()))
        }
        CadHomeOp::ReadUnitOnly { code } => {
            w.record::<Unit>(&code)?;
            Ok(Some(()))
        }
        CadHomeOp::SpendNonce {
            space,
            nonce,
            fire_step,
        } => {
            if fire_step {
                hooks.fire_step();
            }
            let won = w.spend_nonce(space.as_str(), nonce.as_bytes())?;
            if fire_step {
                hooks.step_values.lock().unwrap().push(i64::from(won));
            }
            Ok(won.then_some(()))
        }
        CadHomeOp::CheckNonceAndInsertPart { space, nonce } => {
            let spent = w.is_nonce_spent(space.as_str(), nonce.as_bytes())?;
            hooks.fire_step();
            hooks.step_values.lock().unwrap().push(i64::from(spent));
            w.insert(part("bolt", 1, 1))?;
            Ok(spent.then_some(()))
        }
        CadHomeOp::InsertPartAndSpendNonce { space, nonce } => {
            w.insert(part("bolt", 1, 1))?;
            Ok(w.spend_nonce(space.as_str(), nonce.as_bytes())?
                .then_some(()))
        }
        CadHomeOp::ReadUnitAndSpendNonce { code, space } => {
            let read = w.record::<Unit>(&code)?.expect("seeded");
            let won = w.spend_nonce(space.as_str(), &read.per_metre.to_le_bytes())?;
            hooks.fire_step();
            Ok(won.then_some(()))
        }
        CadHomeOp::PutUnitThenStep { code, per_metre } => {
            w.put_record(Unit {
                code,
                per_metre,
                supplier: Some(text("acme")),
            })?;
            hooks.fire_step();
            Ok(Some(()))
        }
        CadHomeOp::PanicIfRan => panic!("replay must not enter the action"),
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "cad.standing_op")]
#[repr(u8)]
pub enum StandingOp {
    GrantStandsAndPutUnit {
        subject: worth_query_decl::EntityId,
        target_scope: u64,
        grant_label: BoundedString<32>,
        purpose: Option<u32>,
    } = 1,
    TwoPrincipalsAndPutUnit {
        first: worth_query_decl::EntityId,
        second: worth_query_decl::EntityId,
    } = 2,
}

#[worth_query_host::action(
    name = "cad.standing_check",
    writes(Unit),
    with = CadHooks
)]
pub fn standing_check(
    w: &mut Draft<'_, Cad, StandingCheck>,
    hooks: &CadHooks,
    op: StandingOp,
) -> Result<(), Error> {
    match op {
        StandingOp::GrantStandsAndPutUnit {
            subject,
            target_scope,
            grant_label,
            purpose,
        } => {
            w.require(worth_query_host::Precondition::GrantStands {
                subject,
                target: worth_query_host::GrantTarget::Scope(ScopeKey::__from_raw_storage(
                    target_scope,
                )),
                grant: worth_query_host::grant_named(grant_label.as_str().as_bytes()),
                purpose: purpose.map(worth_query_decl::PurposeId::new),
            })?;
            hooks.fire_step();
            w.put_record(Unit {
                code: text("mm"),
                per_metre: 7,
                supplier: None,
            })
        }
        StandingOp::TwoPrincipalsAndPutUnit { first, second } => {
            w.require(worth_query_host::Precondition::PrincipalActive(first))?;
            hooks.fire_step();
            w.require(worth_query_host::Precondition::PrincipalActive(second))?;
            w.put_record(Unit {
                code: text("mm"),
                per_metre: 7,
                supplier: None,
            })
        }
    }
}
