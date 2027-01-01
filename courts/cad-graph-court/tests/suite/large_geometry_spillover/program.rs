//! The CAD program the gate drives, declared as an embedder declares it:
//! features are rows, their solids are what two producers derive from
//! them, and nothing names where a solid's bytes are kept.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, InlineBytes,
    RebacPolicy, Rights, ScopeKey, Timestamp, WorthAbilities, WorthBinaryValue, WorthEntity,
    WorthIndex, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery, WorthScalar,
};
use worth_query_host::{Draft, EntityName, Error, Grant, GrantTarget, Home, HomeId, Session, MAIN};
use worth_query_open::{
    CursorKey, DirectoryMode, HomeBuilder, HomeConfig, ManualClock, Media, RamDisk, RamMedia,
};
use worth_query_ops::OpsDraftAdvancedExt;

pub const HOME: HomeId = HomeId::from_bytes([0xCA; 16]);
pub const MIB: usize = 1 << 20;
/// A three-lumen sweep's shell: 19.47 MiB.
pub const SWEEP: usize = 20_415_775;
/// A 34-slot wrap cut's shell: 25.8 MiB, so with a sweep a base or a tail
/// carries past 45 MiB.
pub const WRAP_CUT: usize = 27_052_033;
/// The faces a wrap cut has per slot.
pub const FACES_PER_SLOT: u32 = 42;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "cad.solid_payload")]
pub struct SolidPayload {
    pub shell_bytes: InlineBytes<{ 32 << 20 }>,
    pub face_count: u32,
}

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "cad.sweep_feature")]
pub struct SweepFeature {
    pub name: BoundedString<64>,
    pub lumens: u32,
    pub revision: u32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "cad.feature_name", max = 64)]
pub struct FeatureName(BoundedString<64>);

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "cad.wrap_cut_feature")]
pub struct WrapCutFeature {
    pub name: FeatureName,
    pub slot_count: u32,
    pub revision: u32,
}

/// A note disclosed exactly with the wrap cut it annotates.
#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "cad.part_note", disclosed_with = WrapCutFeature)]
pub struct PartNote {
    pub feature: EntityRef<WrapCutFeature>,
    pub text: BoundedString<256>,
}

/// A supplier quote whose cost only a sensitive reader is disclosed.
#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "cad.quote")]
pub struct Quote {
    pub name: BoundedString<64>,
    #[worth(sensitive, merge = "lww")]
    pub cost: InlineBytes<{ 32 << 20 }>,
}

/// One part of an assembly; past 16 KiB its mesh is kept outside its row.
#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "cad.assembly_part")]
pub struct AssemblyPart {
    pub name: BoundedString<64>,
    pub mesh: InlineBytes<{ 32 << 20 }>,
}

/// A part's specification sheet, disclosed with its part and short enough
/// to be kept in its row.
#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "cad.part_sheet", disclosed_with = AssemblyPart)]
pub struct PartSheet {
    pub part: EntityRef<AssemblyPart>,
    pub sheet: InlineBytes<{ 16 << 10 }>,
}

#[derive(WorthIndex)]
#[worth(name = "cad.cuts_by_name", on = WrapCutFeature, ordered(name))]
pub struct CutsByName;

#[derive(WorthQuery)]
#[worth(name = "cad.quotes", from = Quote, public, order_by(name))]
pub struct Quotes;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "cad.roles")]
#[repr(u16)]
pub enum Role {
    Cut = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "cad.cut_names", entity = WrapCutFeature, role = Role)]
pub struct CutNames;

#[derive(WorthProducer)]
#[worth(name = "cad.sweep_solver", subject = SweepFeature, output = SolidPayload, reads(SweepFeature::{LUMENS, REVISION}))]
pub struct SweepSolver;

#[derive(WorthProducer)]
#[worth(name = "cad.wrap_cut_solver", subject = WrapCutFeature, output = SolidPayload, reads(WrapCutFeature::{REVISION, SLOT_COUNT}))]
pub struct WrapCutSolver;

#[worth_query_host::action(name = "cad.insert_sweep", writes(SweepFeature))]
pub fn insert_sweep(
    d: &mut Draft<'_, Parts, InsertSweep>,
    name: BoundedString<64>,
) -> Result<EntityRef<SweepFeature>, Error> {
    d.insert(SweepFeature {
        name,
        lumens: 3,
        revision: 0,
    })
}

#[worth_query_host::action(name = "cad.insert_wrap_cut", writes(WrapCutFeature))]
pub fn insert_wrap_cut(
    d: &mut Draft<'_, Parts, InsertWrapCut>,
    name: FeatureName,
    slots: u32,
) -> Result<EntityRef<WrapCutFeature>, Error> {
    d.insert(WrapCutFeature {
        name,
        slot_count: slots,
        revision: 0,
    })
}

#[worth_query_host::action(
    ephemeral,
    name = "cad.insert_named_cut",
    writes(WrapCutFeature, PartNote)
)]
pub fn insert_named_cut(
    d: &mut Draft<'_, Parts, InsertNamedCut>,
    name: FeatureName,
    slots: u32,
    note: BoundedString<256>,
) -> Result<(EntityRef<WrapCutFeature>, EntityName), Error> {
    let raw = name.as_str().as_bytes().to_vec();
    let cut = d.insert(WrapCutFeature {
        name,
        slot_count: slots,
        revision: 0,
    })?;
    let (entity_name, _) = d.name_entity(cut, "cad.cut_names", &raw)?;
    d.insert(PartNote {
        feature: cut,
        text: note,
    })?;
    Ok((cut, entity_name))
}

#[worth_query_host::action(
    name = "cad.insert_sweep_and_cut",
    writes(SweepFeature, WrapCutFeature, PartNote)
)]
pub fn insert_sweep_and_cut(
    d: &mut Draft<'_, Parts, InsertSweepAndCut>,
    sweep_name: BoundedString<64>,
    cut_name: FeatureName,
    slots: u32,
    note: BoundedString<256>,
) -> Result<(EntityRef<SweepFeature>, EntityRef<WrapCutFeature>), Error> {
    let swept = d.insert(SweepFeature {
        name: sweep_name,
        lumens: 3,
        revision: 0,
    })?;
    let raw = cut_name.as_str().as_bytes().to_vec();
    let cut = d.insert(WrapCutFeature {
        name: cut_name,
        slot_count: slots,
        revision: 0,
    })?;
    let (_name, _) = d.name_entity(cut, "cad.cut_names", &raw)?;
    d.insert(PartNote {
        feature: cut,
        text: note,
    })?;
    Ok((swept, cut))
}

#[worth_query_host::action(name = "cad.revise_cut", writes(WrapCutFeature::REVISION))]
pub fn revise_cut(
    d: &mut Draft<'_, Parts, ReviseCut>,
    cut: EntityRef<WrapCutFeature>,
    revision: u32,
) -> Result<(), Error> {
    d.set(cut, WrapCutFeature::REVISION, revision)
}

#[worth_query_host::action(name = "cad.revise_sweep", writes(SweepFeature::REVISION))]
pub fn revise_sweep(
    d: &mut Draft<'_, Parts, ReviseSweep>,
    sweep: EntityRef<SweepFeature>,
    revision: u32,
) -> Result<(), Error> {
    d.set(sweep, SweepFeature::REVISION, revision)
}

#[worth_query_host::action(
    name = "cad.revise_both",
    writes(SweepFeature::REVISION, WrapCutFeature::REVISION)
)]
pub fn revise_both(
    d: &mut Draft<'_, Parts, ReviseBoth>,
    sweep: EntityRef<SweepFeature>,
    cut: EntityRef<WrapCutFeature>,
    revision: u32,
) -> Result<(), Error> {
    d.set(sweep, SweepFeature::REVISION, revision)?;
    d.set(cut, WrapCutFeature::REVISION, revision)
}

#[worth_query_host::action(name = "cad.delete_cut", writes(WrapCutFeature))]
pub fn delete_cut(
    d: &mut Draft<'_, Parts, DeleteCut>,
    cut: EntityRef<WrapCutFeature>,
) -> Result<(), Error> {
    d.delete(cut)
}

#[worth_query_host::action(
    ephemeral,
    name = "cad.insert_assembly",
    writes(AssemblyPart, PartSheet)
)]
pub fn insert_assembly(
    d: &mut Draft<'_, Parts, InsertAssembly>,
    parts: u32,
    sheets_per_part: u32,
    mesh_len: u32,
    sheet_len: u32,
    cost_layout: bool,
) -> Result<Vec<(EntityRef<AssemblyPart>, Vec<EntityRef<PartSheet>>)>, Error> {
    let mut ids = Vec::with_capacity(parts as usize);
    for part_idx in 0..parts as usize {
        let mesh_seed = if cost_layout {
            part_idx as u64
        } else {
            (part_idx * 16 + 15) as u64
        };
        let mesh = InlineBytes::new(shell(mesh_len as usize, mesh_seed))?;
        let id = d.insert(AssemblyPart {
            name: text(&format!("part_{part_idx}")),
            mesh,
        })?;
        let mut sheet_ids = Vec::with_capacity(sheets_per_part as usize);
        for s in 0..sheets_per_part as usize {
            let s_seed = if cost_layout {
                (parts as usize + part_idx) as u64
            } else {
                (part_idx * 16 + s) as u64
            };
            let sheet = InlineBytes::new(shell(sheet_len as usize, s_seed))?;
            sheet_ids.push(d.insert(PartSheet { part: id, sheet })?);
        }
        ids.push((id, sheet_ids));
    }
    Ok(ids)
}

#[worth_query_host::action(name = "cad.insert_single_part", writes(AssemblyPart))]
pub fn insert_single_part(
    d: &mut Draft<'_, Parts, InsertSinglePart>,
    name: BoundedString<64>,
    mesh_len: u32,
    seed: u64,
) -> Result<EntityRef<AssemblyPart>, Error> {
    let mesh = InlineBytes::new(shell(mesh_len as usize, seed))?;
    d.insert(AssemblyPart { name, mesh })
}

#[worth_query_host::action(name = "cad.insert_parts_range", writes(AssemblyPart))]
pub fn insert_parts_range(
    d: &mut Draft<'_, Parts, InsertPartsRange>,
    start: u32,
    end: u32,
    spilled: u32,
    mesh_len: u32,
    inline_len: u32,
) -> Result<worth_query_decl::BoundedVec<EntityRef<AssemblyPart>, 65536>, Error> {
    let mut ids = Vec::with_capacity((end - start) as usize);
    for at in start..end {
        let len = if at < spilled { mesh_len } else { inline_len } as usize;
        let mesh = InlineBytes::new(shell(len, u64::from(at)))?;
        ids.push(d.insert(AssemblyPart {
            name: text(&format!("row_{at:08}")),
            mesh,
        })?);
    }
    Ok(worth_query_decl::BoundedVec::new(ids)?)
}

#[worth_query_host::action(name = "cad.insert_quotes_batch", writes(Quote))]
pub fn insert_quotes_batch(
    d: &mut Draft<'_, Parts, InsertQuotesBatch>,
    start: u32,
    end: u32,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Quote>, 65536>, Error> {
    let cost = InlineBytes::new(vec![7; 64])?;
    let mut ids = Vec::with_capacity((end - start) as usize);
    for at in start..end {
        ids.push(d.insert(Quote {
            name: text(&format!("quote_{at}")),
            cost: cost.clone(),
        })?);
    }
    Ok(worth_query_decl::BoundedVec::new(ids)?)
}

#[worth_query_host::action(name = "cad.insert_quote", writes(Quote))]
pub fn insert_quote(
    d: &mut Draft<'_, Parts, InsertQuote>,
    name: BoundedString<64>,
    fill: u8,
    len: u32,
) -> Result<EntityRef<Quote>, Error> {
    let cost = InlineBytes::new(vec![fill; len as usize])?;
    d.insert(Quote { name, cost })
}

#[worth_query_host::action(name = "cad.set_quote_name", writes(Quote::NAME))]
pub fn set_quote_name(
    d: &mut Draft<'_, Parts, SetQuoteName>,
    quote: EntityRef<Quote>,
    name: BoundedString<64>,
) -> Result<(), Error> {
    d.set(quote, Quote::NAME, name)
}

#[worth_query_host::action(name = "cad.set_quote_cost", writes(Quote::COST))]
pub fn set_quote_cost(
    d: &mut Draft<'_, Parts, SetQuoteCost>,
    quote: EntityRef<Quote>,
    fill: u8,
    len: u32,
) -> Result<(), Error> {
    let cost = InlineBytes::new(vec![fill; len as usize])?;
    d.set(quote, Quote::COST, cost)
}

#[worth_query_host::action(name = "cad.set_part_name", writes(AssemblyPart::NAME))]
pub fn set_part_name(
    d: &mut Draft<'_, Parts, SetPartName>,
    part: EntityRef<AssemblyPart>,
    name: BoundedString<64>,
) -> Result<(), Error> {
    d.set(part, AssemblyPart::NAME, name)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "cad.operations")]
pub enum Operations {
    Replicate,
}

worth_program! {
    pub struct Parts;
    name: "cad.parts",
    version: 1,

    declare: [
        CutsByName, SweepFeature, WrapCutFeature, PartNote, Quote, AssemblyPart, PartSheet,
        Operations, SweepSolver, WrapCutSolver,
        InsertSweep, InsertWrapCut, InsertNamedCut, InsertSweepAndCut,
        ReviseCut, ReviseSweep, ReviseBoth, DeleteCut,
        InsertAssembly, InsertSinglePart, InsertPartsRange,
        InsertQuotesBatch, InsertQuote, SetQuoteName, SetQuoteCost, SetPartName,
        CutNames, Quotes,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// `len` bytes no compression shrinks, drawn from `seed`.
pub fn shell(len: usize, seed: u64) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15 ^ seed;
    let mut bytes = Vec::with_capacity(len + 8);
    while bytes.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(len);
    bytes
}

fn payload(len: usize, seed: u64, face_count: u32) -> SolidPayload {
    SolidPayload {
        shell_bytes: InlineBytes::new(shell(len, seed)).expect("a shell within its bound"),
        face_count,
    }
}

/// What the sweep solver derives from a sweep of `lumens` at `revision`.
pub fn sweep_solid(lumens: u32, revision: u32) -> SolidPayload {
    payload(SWEEP, seed(1, lumens, revision), lumens * 6)
}

/// What the wrap-cut solver derives from `slots` at `revision`.
pub fn wrap_cut_solid(slots: u32, revision: u32) -> SolidPayload {
    wrap_cut_solid_of(WRAP_CUT, slots, revision)
}

/// [`wrap_cut_solid`] with a shell of `len` bytes.
pub fn wrap_cut_solid_of(len: usize, slots: u32, revision: u32) -> SolidPayload {
    payload(len, seed(2, slots, revision), slots * FACES_PER_SLOT)
}

fn seed(kind: u64, count: u32, revision: u32) -> u64 {
    kind << 48 | u64::from(count) << 16 | u64::from(revision)
}

/// The home's builder on `media` or a directory, with both solvers.
pub fn solvers(builder: HomeBuilder<Parts>) -> HomeBuilder<Parts> {
    sized(builder, SWEEP, WRAP_CUT)
}

/// [`solvers`] deriving shells of `sweep` and `cut` bytes, so a twin home
/// can derive the same parts with short shells.
pub fn sized(builder: HomeBuilder<Parts>, sweep: usize, cut: usize) -> HomeBuilder<Parts> {
    builder
        .bind_producer::<SweepSolver>(move |reads, id| {
            let lumens = reads.read_field(id, SweepFeature::LUMENS)?;
            let revision = reads.read_field(id, SweepFeature::REVISION)?;
            Ok(payload(sweep, seed(1, lumens, revision), lumens * 6))
        })
        .bind_producer::<WrapCutSolver>(move |reads, id| {
            let slots = reads.read_field(id, WrapCutFeature::SLOT_COUNT)?;
            let revision = reads.read_field(id, WrapCutFeature::REVISION)?;
            let faces = slots * FACES_PER_SLOT;
            Ok(payload(cut, seed(2, slots, revision), faces))
        })
}

/// One configuration for every process of `home`: commits up to 64 MiB
/// and one step of undo history, so a deleted solid can be reclaimed.
pub fn config_of(home: HomeId) -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(home, clock, CursorKey::new([0xCB; 32]))
        .birth_key(crate::suite::paired_key())
        .storage(worth_query_open::StoragePolicy {
            max_commit_bytes: 64 << 20,
            ..Default::default()
        })
        .delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        })
}

pub fn config() -> HomeConfig {
    config_of(HOME)
}

/// The home on `media`, which must open.
pub fn open(media: impl Media + 'static) -> Home<Parts> {
    solvers(worth_query_open::HomeBuilder::<Parts>::new(media, config()))
        .open()
        .unwrap()
        .0
}

/// The home in `dir`, created or reopened as `mode` says.
pub fn directory(dir: &Path, mode: DirectoryMode) -> Home<Parts> {
    solvers(worth_query_open::HomeBuilder::<Parts>::directory(
        dir,
        mode,
        config(),
    ))
    .open()
    .unwrap()
    .0
}

/// The abilities an engineer holds on every row.
pub const ENGINEER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
    Ability::Delete,
];
/// A reviewer who may read and merge, refused every sensitive field.
pub const READER: &[Ability] = &[Ability::Read, Ability::Merge];

/// Registers `name` holding `abilities` on every row and on `MAIN`, with
/// the branch rights that go with them.
pub fn principal(home: &Home<Parts>, name: &str, abilities: &[Ability]) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let mut branch = abilities.to_vec();
    branch.extend([Ability::Enter, Ability::Fork]);
    if abilities.contains(&Ability::Write) {
        branch.push(Ability::Commit);
    }
    for (label, target, held) in [
        (
            name.to_owned(),
            GrantTarget::Scope(ScopeKey::DEFAULT),
            abilities,
        ),
        (
            format!("{name}@main"),
            GrantTarget::Branch(MAIN),
            &branch[..],
        ),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        let grant = Grant::allow(id, who, Rights::of(held), target);
        home.govern(|tx| tx.grant(&grant)).unwrap();
    }
    who
}

/// Runs one installed action on `session`.
pub fn run_action<A>(session: &Session<Parts>, input: A) -> Result<A::Made, Error>
where
    Parts: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<
            Parts,
            Basis = worth_query_decl::lowering::Latest,
            Refusal = Error,
        > + worth_query_decl::lowering::WorthRow,
{
    session.act(input).map_err(Error::from)
}

pub fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).unwrap()
}

pub fn feature_name(value: &str) -> FeatureName {
    FeatureName::new(value).unwrap()
}

/// Every blob segment of `disk` rots a byte in each 16 KiB past its first,
/// so each 64 KiB chunk a segment holds is corrupted; the segments' index
/// files are left whole.
pub fn corrupt_blobs(disk: &RamDisk) -> usize {
    let media = RamMedia::new(disk);
    let mut corrupted = 0;
    for name in media.list("blobs/segments").unwrap_or_default() {
        if !name.ends_with(".seg") {
            continue;
        }
        let path = format!("blobs/segments/{name}");
        let bytes = disk.contents(&path).unwrap();
        for at in (0..bytes.len()).step_by(16 << 10).skip(1) {
            assert!(disk.corrupt(&path, at, &[!bytes[at]]));
            corrupted += 1;
        }
    }
    corrupted
}

/// Every blob segment in the home at `dir` rots as [`corrupt_blobs`] says.
pub fn corrupt_blob_files(dir: &Path) -> usize {
    let mut corrupted = 0;
    for entry in std::fs::read_dir(dir.join("blobs/segments")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|kind| kind != "seg") {
            continue;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let len = file.metadata().unwrap().len();
        for at in (16 << 10..len).step_by(16 << 10) {
            let mut byte = [0];
            file.seek(SeekFrom::Start(at)).unwrap();
            file.read_exact(&mut byte).unwrap();
            file.seek(SeekFrom::Start(at)).unwrap();
            file.write_all(&[!byte[0]]).unwrap();
            corrupted += 1;
        }
        file.sync_all().unwrap();
    }
    corrupted
}

/// An empty directory `name` under the target's scratch space.
pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
