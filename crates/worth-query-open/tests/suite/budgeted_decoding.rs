//! A stored field decodes within the stored decode budget wherever it is
//! read. A typed write nested deeper than the budget admits is refused as
//! it is written, so it never reaches the head to brick its reads; bytes a
//! foreign writer laid out past the budget are refused by the declared
//! invariant that reads them, before its decoder recurses past the budget,
//! and the head keeps what it held. Fixed-width digests and a big
//! integer's limbs are bounded by their bytes, so a large manifest of them
//! is written, read and reopened like any other.

use worth_query_decl::lowering::{ChangedKey, ValueError, WorthInvariant};
use worth_query_decl::{
    lowering::ColumnReader, lowering::ColumnWriter, lowering::TypeFingerprint, worth_program,
    BigInt, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeRows, Violation, WorthAction,
    WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Acted, Error, GrantTarget, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, grant, EDITOR, SCOPE};

/// An outline nested `0` levels deep: one byte per level, each level read
/// as its own value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline(u32);

impl WorthBinaryValue for Outline {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("sketch.outline", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write_tag_u8(u8::from(self.0 > 0));
        match self.0 {
            0 => Ok(()),
            deeper => out.write(&Outline(deeper - 1)),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match input.read_tag_u8()? {
            0 => Ok(Outline(0)),
            1 => Ok(Outline(input.read::<Outline>()?.0 + 1)),
            tag => Err(ValueError::UnknownTag { tag: tag.into() }),
        }
    }
}

/// An outline as a foreign writer lays it out: every level's byte written
/// flat, where a typed writer would refuse past the stored depth, and
/// read back level by level as [`Outline`] reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrawl(u32);

impl WorthBinaryValue for Scrawl {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("sketch.scrawl", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        (0..self.0).for_each(|_| out.write_tag_u8(1));
        out.write_tag_u8(0);
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match input.read_tag_u8()? {
            0 => Ok(Scrawl(0)),
            1 => Ok(Scrawl(input.read::<Scrawl>()?.0 + 1)),
            tag => Err(ValueError::UnknownTag { tag: tag.into() }),
        }
    }
}

/// Derived containers expose the manual foreign encodings as Unknown.
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "sketch.drawing")]
pub struct Drawing(Outline);
#[derive(Clone, Copy, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "sketch.import")]
pub struct Import(Scrawl);

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "sketch.digests")]
pub struct Digests(Vec<[u8; 32]>);

#[derive(WorthEntity)]
#[worth(name = "sketch.sketch")]
pub struct Sketch {
    #[worth(weak_ref = "archival drawing, targets may disappear")]
    pub outline: Drawing,
    #[worth(weak_ref = "foreign drawing, targets may disappear")]
    pub scrawl: Import,
}

/// A release: its files' digests and their total size in bytes.
#[derive(WorthEntity)]
#[worth(name = "sketch.release")]
pub struct Release {
    pub digests: Digests,
    pub total: BigInt,
}

/// No scrawl nests past 1000 levels.
pub struct OutlineDepth;

impl ::worth_query_decl::__macro::WorthDeclaration for OutlineDepth {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for OutlineDepth {
    const NAME: &'static str = "sketch.outline_depth";
    type Entity = Sketch;

    fn prepare_scope(changed: ChangedKey<'_, Sketch>) -> Scope<Sketch> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Sketch>, sketches: ScopeRows<'_, Sketch>) -> Result<(), Violation> {
        for sketch in sketches.iter() {
            if sketch.get(Sketch::SCRAWL)?.0 .0 > 1000 {
                return Err(Violation::new("a scrawl nests past 1000 levels"));
            }
        }
        Ok(())
    }
}

#[derive(WorthAction)]
#[worth(name = "sketch.draw", writes(Sketch, Release))]
pub struct Draw {}

#[worth_query_host::action(name = "sketch.core.insert_sketch", writes(Sketch))]
pub fn insert_sketch(
    d: &mut worth_query_host::Draft<'_, Sketching, InsertSketch>,
    scope: Option<u64>,
    outline_depth: u32,
    scrawl_depth: u32,
) -> Result<worth_query_decl::EntityRef<Sketch>, worth_query_host::Error> {
    let row = Sketch {
        outline: Drawing(Outline(outline_depth)),
        scrawl: Import(Scrawl(scrawl_depth)),
    };
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(row),
        None => d.insert(row),
    }
}

#[worth_query_host::action(name = "sketch.core.insert_release", writes(Release))]
pub fn insert_release(
    d: &mut worth_query_host::Draft<'_, Sketching, InsertRelease>,
    scope: Option<u64>,
    digests: Digests,
    total: BigInt,
) -> Result<worth_query_decl::EntityRef<Release>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Release { digests, total }),
        None => d.insert(Release { digests, total }),
    }
}

worth_program! {
    pub struct Sketching;
    name: "sketch.core",
    version: 1,


    declare: [OutlineDepth, Sketch, Release, Draw, InsertSketch, InsertRelease],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn drawer() -> Session<Sketching> {
    drawer_on(&RamDisk::new())
}

/// The drawer of the home on `disk`, opened fresh or reopened; the same
/// key and grant labels name the same principal and grants again.
fn drawer_on(disk: &RamDisk) -> Session<Sketching> {
    let home = worth_query_open::HomeBuilder::<Sketching>::new(RamMedia::new(disk), config())
        .open()
        .unwrap()
        .0;
    let who = home
        .govern(|tx| tx.set_principal(b"drawer", true))
        .unwrap()
        .0;
    grant(&home, ("drawer", who), EDITOR, GrantTarget::Scope(SCOPE));
    grant(
        &home,
        ("drawer@main", who),
        EDITOR,
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

fn draw(
    session: &Session<Sketching>,
    (outline, scrawl): (u32, u32),
) -> Result<EntityRef<Sketch>, Error> {
    session
        .act(Run::fresh(InsertSketch {
            scope: None,
            outline_depth: outline,
            scrawl_depth: scrawl,
        }))
        .and_then(Acted::executed)
        .map(|(sketch, _)| sketch)
}

#[test]
fn a_typed_write_past_the_stored_depth_is_refused_as_it_is_written() {
    let session = drawer();
    let held = draw(&session, (62, 0)).expect("64 levels fit the stored budget");
    let head = session.pin().unwrap().commit();
    for depth in [63, 1_000_000] {
        match draw(&session, (depth, 0)) {
            Err(ref e) if e.invariant().is_some() => {
                panic!("refused as written, before any rule runs")
            }
            Err(refused) => assert!(
                refused.to_string().contains("depth budget of 64"),
                "{refused}"
            ),
            Ok(_) => panic!("an outline {depth} levels deep must be refused"),
        }
    }
    let pinned = session.pin().unwrap();
    assert_eq!(pinned.commit(), head, "the refused writes left the head");
    assert_eq!(pinned.row(held).unwrap().outline, Drawing(Outline(62)));
}

#[test]
fn an_invariant_reading_a_payload_past_the_decode_budget_refuses_the_commit() {
    let session = drawer();
    let held = draw(&session, (0, 62)).expect("64 levels decode within the stored budget");
    let head = session.pin().unwrap().commit();
    match draw(&session, (0, 100)) {
        Err(ref e) if e.invariant().is_some() => {
            let v = e.invariant().unwrap();
            assert_eq!(v.rule(), OutlineDepth::NAME);
            assert!(
                v.message().contains("depth budget of 64"),
                "{}",
                v.message()
            );
        }
        other => panic!("an over-budget scrawl must be refused, got {other:?}"),
    }
    let pinned = session.pin().unwrap();
    assert_eq!(pinned.commit(), head, "the refused commit left the head");
    assert_eq!(pinned.row(held).unwrap().scrawl, Import(Scrawl(62)));
}

#[test]
fn a_manifest_of_many_digests_and_a_wide_integer_reopens_cleanly() {
    let disk = RamDisk::new();
    let digests = Digests(
        (0..32_768u32)
            .map(|file| [file.to_le_bytes()[0]; 32])
            .collect(),
    );
    let total = BigInt::from_limbs(false, vec![u32::MAX; 300_000]).unwrap();
    let release = {
        let session = drawer_on(&disk);
        session
            .act(Run::fresh(InsertRelease {
                scope: None,
                digests: digests.clone(),
                total: total.clone(),
            }))
            .and_then(Acted::executed)
            .expect("32768 digests are 32768 items, and limbs are bytes")
            .0
    };
    let reopened = drawer_on(&disk).pin().unwrap().row(release).unwrap();
    assert_eq!(reopened.digests, digests);
    assert_eq!(reopened.total, total);
}
