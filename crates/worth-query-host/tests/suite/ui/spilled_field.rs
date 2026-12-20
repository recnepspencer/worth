// The lawful door: an ordinary typed field of 25.8 MiB goes in through
// `Draft::insert` and comes back through `PinnedSnapshot::row`. The home
// keeps its bytes outside the row; nothing here names a blob. The wrap
// cut's journey runs on: renamed beside its solid, recut, checkpointed and
// read back cold, through `worth-query-decl` and `worth-query-host` alone.
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, InlineBytes, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthSchema,
};
use worth_query_host::{
    Ability, CursorKey, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, RamDisk,
    RamMedia, Rights, Run, ScopeKey, Timestamp, MAIN,
};

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "cad.solid_payload")]
pub struct SolidPayload {
    pub shell_bytes: InlineBytes<{ 32 << 20 }>,
    pub face_count: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "cad.solid_body")]
pub struct SolidBody {
    pub name: BoundedString<128>,
    pub solid: SolidPayload,
}

#[derive(WorthAction)]
#[worth(action = "cad.create_body", writes(SolidBody))]
pub struct CreateBody {}

worth_program! {
    pub struct Solids;
    name: "cad.solids",
    version: 1,
    entities: [SolidBody],
    actions: [CreateBody],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(HomeId::from_bytes([42; 16]), clock, CursorKey::new([7; 32]))
        .with_max_commit_bytes(64 << 20)
}

fn main() {
    let disk = RamDisk::new();
    let (home, _) = Home::<Solids>::open(RamMedia::new(&disk), config()).unwrap();
    let governance = home.governance();
    let engineer = governance.register_principal(b"engineer").unwrap();
    let rows = [Ability::Read, Ability::ReadSensitive, Ability::Write];
    let branch = [rows.as_slice(), &[Ability::Enter, Ability::Fork, Ability::Commit]].concat();
    for (label, target, abilities) in [
        ("rows", GrantTarget::Scope(ScopeKey::DEFAULT), rows.as_slice()),
        ("main", GrantTarget::Branch(MAIN), branch.as_slice()),
    ] {
        let id = governance.grant_id(label.as_bytes());
        let grant = Grant::allow(id, engineer, Rights::of(abilities), target);
        governance.grant(&grant).unwrap();
    }
    let session = home.session(engineer).unwrap();
    let wrap_cut = SolidPayload {
        shell_bytes: InlineBytes::new(vec![0xCD; 25_800_000]).unwrap(),
        face_count: 1_420,
    };
    let (body, _) = session
        .act::<CreateBody, _>(Run::Fresh, engineer, None, |draft| {
            draft.insert(SolidBody {
                name: BoundedString::new("wrap_cut_34")?,
                solid: wrap_cut.clone(),
            })
        })
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(session.pin().unwrap().row(body).unwrap().solid, wrap_cut);

    let recut = SolidPayload {
        shell_bytes: InlineBytes::new(vec![0xCE; 25_800_000]).unwrap(),
        face_count: 1_428,
    };
    session
        .act::<CreateBody, _>(Run::Fresh, engineer, None, |draft| {
            draft.set(body, SolidBody::NAME, BoundedString::new("wrap_cut_34b")?)?;
            draft.set(body, SolidBody::SOLID, recut.clone())
        })
        .unwrap()
        .executed()
        .unwrap();
    home.checkpoint().unwrap();
    drop(session);
    home.close().unwrap();
    drop(home);

    let (home, _) = Home::<Solids>::open(RamMedia::new(&disk), config()).unwrap();
    let row = home.session(engineer).unwrap().pin().unwrap().row(body).unwrap();
    assert_eq!((row.name.as_str(), row.solid), ("wrap_cut_34b", recut));
}
