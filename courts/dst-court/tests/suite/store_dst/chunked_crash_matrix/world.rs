//! The home every case cuts: plates whose labels a row holds in place, so
//! that enough of them make one long WAL record, and solids whose shells
//! are long enough to be kept outside their rows.

use std::sync::Arc;

use worth_query_decl::lowering::{Action, Latest, WorthAction};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, InlineBytes,
    RebacPolicy, Rights, ScopeKey, Timestamp, WorthAbilities, WorthEntity,
};
use worth_query_host::{
    Acted, Draft, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, Run, Session, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, Media, RamDisk, RamMedia};

pub const HOME: HomeId = HomeId::from_bytes([0xC7; 16]);
pub const MIB: usize = 1 << 20;
/// The slice of a record each chunk frame carries.
pub const SLICE: usize = 4 * MIB;
/// The longest label a row holds in place: one byte more leaves the row.
pub const IN_PLACE: usize = 16 * 1024 - 1;

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "crash.plate")]
pub struct Plate {
    pub label: BoundedString<{ 16 * 1024 }>,
}

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "crash.solid")]
pub struct Solid {
    pub name: BoundedString<64>,
    pub shell: InlineBytes<{ 32 << 20 }>,
}

#[worth_query_host::action(name = "crash.insert_plates", writes(Plate))]
pub fn insert_plates(
    d: &mut Draft<'_, Crashes, InsertPlates>,
    start: u32,
    count: u32,
    len: u32,
) -> Result<Vec<(EntityRef<Plate>, Plate)>, Error> {
    let mut out = Vec::with_capacity(count as usize);
    for n in 0..count {
        let row = Plate {
            label: label((start + n) as usize, len as usize),
        };
        let id = d.insert(row.clone())?;
        out.push((id, row));
    }
    Ok(out)
}

#[worth_query_host::action(name = "crash.insert_solids", writes(Solid))]
pub fn insert_solids(
    d: &mut Draft<'_, Crashes, InsertSolids>,
    name: BoundedString<64>,
    len: u32,
    count: u8,
    first_seed: u8,
) -> Result<Vec<(EntityRef<Solid>, Solid)>, Error> {
    let mut out = Vec::with_capacity(usize::from(count));
    for n in 0..count {
        let row = solid(name.as_str(), len as usize, first_seed.wrapping_add(n));
        let id = d.insert(row.clone())?;
        out.push((id, row));
    }
    Ok(out)
}

#[worth_query_host::action(name = "crash.reshell_solid", writes(Solid::SHELL))]
pub fn reshell_solid(
    d: &mut Draft<'_, Crashes, ReshellSolid>,
    solid_ref: EntityRef<Solid>,
    len: u32,
    seed: u8,
) -> Result<Solid, Error> {
    let row = solid("solid", len as usize, seed);
    d.set(solid_ref, Solid::SHELL, row.shell.clone())?;
    Ok(row)
}

#[worth_query_host::action(name = "crash.delete_solid", writes(Solid))]
pub fn delete_solid(
    d: &mut Draft<'_, Crashes, DeleteSolid>,
    solid_ref: EntityRef<Solid>,
) -> Result<(), Error> {
    d.delete(solid_ref)
}

#[worth_query_host::action(name = "crash.insert_cut_commit", writes(Plate, Solid))]
pub fn insert_cut_commit(
    d: &mut Draft<'_, Crashes, InsertCutCommit>,
    shell_len: u32,
    plates_bytes: u32,
) -> Result<(), Error> {
    d.insert(solid("cut", shell_len as usize, 0xEE))?;
    for row in plates(plates_bytes as usize) {
        d.insert(row)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "crash.operations")]
pub enum Operations {
    Replicate,
}

worth_program! {
    pub struct Crashes;
    name: "crash.program",
    version: 1,
    declare: [
        Plate,
        Solid,
        Operations,
        InsertPlates,
        InsertSolids,
        InsertCutCommit,
        ReshellSolid,
        DeleteSolid,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// One configuration for every process: commits up to 64 MiB, and one
/// step of undo history, so a deleted solid's shell can be reclaimed.
pub fn config() -> HomeConfig {
    config_of(HOME)
}

/// A restore runs apart under a home id of its own.
pub fn config_of(home: HomeId) -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(home, clock, CursorKey::new([0xC8; 32]))
        .birth_key(crate::suite::birth_key())
        .storage(worth_query_open::StoragePolicy {
            max_commit_bytes: 64 << 20,
            ..Default::default()
        })
        .delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        })
}

/// The home on `media`, which must open.
pub fn open(media: impl Media + 'static) -> Home<Crashes> {
    worth_query_open::HomeBuilder::<Crashes>::new(media, config())
        .open()
        .expect("the home opens")
        .0
}

/// Registers the engineer, who may read, write, merge and delete every row
/// and commit to `MAIN`.
pub fn engineer(home: &Home<Crashes>) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(b"engineer", true))
        .map(|(answer, _)| answer)
        .expect("a principal");
    let rows = [
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Merge,
        Ability::Delete,
    ];
    let branch = [
        rows.as_slice(),
        &[Ability::Enter, Ability::Fork, Ability::Commit],
    ]
    .concat();
    for (label, target, abilities) in [
        (
            "rows",
            GrantTarget::Scope(ScopeKey::DEFAULT),
            rows.as_slice(),
        ),
        ("main", GrantTarget::Branch(MAIN), branch.as_slice()),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        let grant = Grant::allow(id, who, Rights::of(abilities), target);
        home.govern(|tx| tx.grant(&grant))
            .map(|_| ())
            .expect("the grant");
    }
    who
}

/// Runs one declared action as the session's principal.
pub fn edit<A>(session: &Session<Crashes>, input: A) -> Result<A::Output, Error>
where
    Crashes: worth_query_decl::lowering::Declares<Action, A>,
    A: InstalledAction<Crashes, Refusal = Error> + WorthAction<Basis = Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(done, _)| done)
}

/// A label of exactly `len` bytes that names `rank`.
pub fn label(rank: usize, len: usize) -> BoundedString<{ 16 * 1024 }> {
    // Repeated padding packs into a single WAL frame. Vary the bytes
    // independently of the operation stream so replay draws stay stable.
    let mut rng = dst_court::Rng::new(rank as u64);
    let mut name = format!("{rank:08}");
    name.extend((name.len()..len).map(|_| char::from(b'!' + (rng.next_u64() >> 58) as u8)));
    BoundedString::new(name).expect("the name fits its bound")
}

/// A solid whose shell of `len` bytes no compression shrinks.
pub fn solid(name: &str, len: usize, seed: u8) -> Solid {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64 ^ u64::from(seed);
    let shell: Vec<u8> = (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 56) as u8
        })
        .collect();
    Solid {
        name: BoundedString::new(name).expect("the name fits its bound"),
        shell: InlineBytes::new(shell).expect("the shell fits its bound"),
    }
}

/// Plates of in-place labels adding up to `bytes`.
pub fn plates(bytes: usize) -> Vec<Plate> {
    (0..bytes.div_ceil(IN_PLACE))
        .map(|rank| Plate {
            label: label(rank, IN_PLACE.min(bytes - rank * IN_PLACE).max(8)),
        })
        .collect()
}

/// The rows the seed state holds, and the head they were written at.
pub struct Seed {
    pub who: EntityId,
    pub plates: Vec<(EntityRef<Plate>, Plate)>,
    pub solids: Vec<(EntityRef<Solid>, Solid)>,
}

/// Writes the seed state on `disk` and closes its home cleanly.
pub fn seed(disk: &RamDisk) -> Seed {
    let home = open(RamMedia::new(disk));
    let who = engineer(&home);
    let session = home.session(who).expect("a session");
    let plates = (0..4)
        .map(|rank| {
            edit(
                &session,
                InsertPlates {
                    start: rank,
                    count: 1,
                    len: 64,
                },
            )
            .expect("the edit")
            .pop()
            .expect("one plate")
        })
        .collect();
    let kept = edit(
        &session,
        InsertSolids {
            name: BoundedString::new("kept").expect("fits"),
            len: 3 * 64 * 1024 + 1,
            count: 1,
            first_seed: 0x5A,
        },
    )
    .expect("the edit")
    .pop()
    .expect("one solid");
    drop(session);
    worth_query_ops::OpsHome::new(&home)
        .checkpoint()
        .expect("a checkpoint");
    home.close().expect("a close");
    Seed {
        who,
        plates,
        solids: vec![kept],
    }
}

/// Every WAL segment's bytes, in name order.
pub fn wal(disk: &RamDisk) -> Vec<(String, Vec<u8>)> {
    let mut names = RamMedia::new(disk).list("wal").expect("the wal dir lists");
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let path = format!("wal/{name}");
            let bytes = disk.contents(&path).expect("the segment reads");
            (path, bytes)
        })
        .collect()
}
