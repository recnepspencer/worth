//! The CAD program the gate drives, declared as an embedder declares it:
//! features are rows, their solids are what two producers derive from
//! them, and nothing names where a solid's bytes are kept.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, InlineBytes,
    RebacPolicy, Rights, ScopeKey, Timestamp, WorthAbilities, WorthAction, WorthBinaryValue,
    WorthEntity, WorthIndex, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
    WorthScalar,
};
use worth_query_host::{Acted, Error, Grant, GrantTarget, Home, HomeId, Run, Session, MAIN};
use worth_query_open::{
    CursorKey, DirectoryMode, HomeBuilder, HomeConfig, ManualClock, Media, RamDisk, RamMedia,
};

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

#[derive(WorthAction)]
#[worth(
    name = "cad.edit",
    writes(SweepFeature, WrapCutFeature, PartNote, Quote, AssemblyPart, PartSheet)
)]
pub struct Edit {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "cad.operations")]
pub enum Operations {
    Replicate,
}

worth_program! {
    pub struct Parts;
    name: "cad.parts",
    version: 1,





    declare: [CutsByName, SweepFeature, WrapCutFeature, PartNote, Quote, AssemblyPart, PartSheet, Operations, SweepSolver, WrapCutSolver, Edit, CutNames, Quotes],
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

/// Runs one edit as the session's principal.
pub fn edit<T>(
    session: &Session<Parts>,
    mut write: impl FnMut(&mut worth_query_host::Draft<'_, Parts, Edit>) -> Result<T, Error>,
) -> Result<T, Error> {
    session
        .act(Run::fresh(session.principal(), Edit {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(done, _)| done)
}

pub fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).unwrap()
}

/// A wrap cut named `name` of `slots` slots at revision 0.
pub fn wrap_cut(name: &str, slots: u32) -> WrapCutFeature {
    WrapCutFeature {
        name: FeatureName::new(name).unwrap(),
        slot_count: slots,
        revision: 0,
    }
}

/// A three-lumen sweep named `name` at revision 0.
pub fn sweep(name: &str) -> SweepFeature {
    SweepFeature {
        name: text(name),
        lumens: 3,
        revision: 0,
    }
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
