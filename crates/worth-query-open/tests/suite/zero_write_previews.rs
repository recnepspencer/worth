//! A previewed action settles every derived output and judges every rule
//! exactly as its commit would, yet leaves the home's directory, its log
//! and its blob store untouched: what `inspect` reads lives only in memory.

/// Everything a pinned snapshot or a preview shows of a sheet: its
/// fields, its rendering and its drawing's bytes, each as the reader is
/// allowed to observe them.
fn seen(
    snapshot: &impl worth_query_host::ReadSource<Sheets>,
    sheet: worth_query_decl::EntityRef<Sheet>,
) -> String {
    let view = snapshot
        .as_view()
        .view(sheet)
        .map(|view| (view.kind, view.size));
    let rendering = snapshot.as_view().output::<Render>(sheet);
    let drawing = snapshot
        .as_view()
        .open_blob(sheet, Sheet::DRAWING)
        .map(|reader| reader.map(read_out));
    format!("{view:?} {rendering:?} {drawing:?}")
}

mod authority;
mod cold_dry_run;
mod on_disk;
mod release_fence;
mod rule_refusals;
mod sequencing;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use worth_query_decl::lowering::{
    ChangedKey, RuleChanges, RuleDecl, Watch, WorthBoundChangeRule, WorthBoundInvariant, WorthRule,
};
use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeKey,
    ScopeRows, Violation, WorthBinaryValue, WorthEntity, WorthProducer,
};
use worth_query_host::{Draft, Error, Home, Session, StagedBlobId, WorldRead};
use worth_query_open::{CursorKey, DirectoryMode, HomeBuilder, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::MediaCounterSnapshot;

use super::directory_open::image;
use super::fixture::{clock, Drawing, HOME};

#[derive(WorthEntity)]
#[worth(name = "sheet.sheet")]
pub struct Sheet {
    pub kind: i64,
    pub size: u32,
    #[worth(sensitive)]
    pub drawing: Option<BlobField<Drawing>>,
}

/// A sheet's rendering: `size` bytes, out of line past one page.
#[derive(WorthProducer)]
#[worth(name = "sheet.render", subject = Sheet, output = Vec<u8>, reads(Sheet::SIZE))]
pub struct Render;

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "sheet.draw_op")]
#[repr(u8)]
pub enum DrawOp {
    Noop = 1,
    Insert {
        kind: i64,
        size: u32,
    } = 2,
    InsertInScope {
        scope: u64,
        kind: i64,
        size: u32,
    } = 3,
    SetSize {
        row: EntityRef<Sheet>,
        size: u32,
    } = 4,
    SetKind {
        row: EntityRef<Sheet>,
        kind: i64,
    } = 5,
    AttachBlob {
        row: EntityRef<Sheet>,
        staged: StagedBlobId,
    } = 6,
    InsertWithBlob {
        size: u32,
        staged: StagedBlobId,
    } = 7,
    InsertAttachResizeThenFail {
        size: u32,
        staged: StagedBlobId,
        base: EntityRef<Sheet>,
        new_size: u32,
    } = 8,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.draw_out",version=1,life=owner)]
pub struct DrawOut {
    pub sheets: worth_query_decl::BoundedVec<EntityRef<Sheet>, 4096>,
}

#[worth_query_host::action(name = "sheet.draw", writes(Sheet))]
pub fn draw_action(
    w: &mut Draft<'_, Sheets, Draw>,
    ops: worth_query_decl::BoundedVec<DrawOp, 4096>,
) -> Result<DrawOut, Error> {
    let mut out = DrawOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            DrawOp::Noop => {}
            DrawOp::Insert { kind, size } => {
                out.sheets.try_push(w.insert(Sheet {
                    kind,
                    size,
                    drawing: None,
                })?)?;
            }
            DrawOp::InsertInScope { scope, kind, size } => {
                out.sheets
                    .try_push(
                        w.in_scope(ScopeKey::__from_raw_storage(scope))
                            .insert(Sheet {
                                kind,
                                size,
                                drawing: None,
                            })?,
                    )?;
            }
            DrawOp::SetSize { row, size } => w.set(row, Sheet::SIZE, size)?,
            DrawOp::SetKind { row, kind } => w.set(row, Sheet::KIND, kind)?,
            DrawOp::AttachBlob { row, staged } => w.attach_blob(row, Sheet::DRAWING, staged)?,
            DrawOp::InsertWithBlob { size, staged } => {
                let row = w.insert(sheet(size))?;
                w.attach_blob(row, Sheet::DRAWING, staged)?;
                out.sheets.try_push(row)?;
            }
            DrawOp::InsertAttachResizeThenFail {
                size,
                staged,
                base,
                new_size,
            } => {
                let wide = w.insert(sheet(size))?;
                w.attach_blob(wide, Sheet::DRAWING, staged)?;
                w.set(base, Sheet::SIZE, new_size)?;
                return Err(Error::not_found_entity(wide.id()));
            }
        }
    }
    Ok(out)
}

pub type Draw = DrawAction;

pub const KINDS: &str = "sheet.kinds";
pub const BUDGET: &str = "sheet.budget";
pub const FOREIGN: &str = "sheet kind not drawn here";
pub const OVER: &str = "sheets over their budget (witnesses: sheet.sheet.size)";
pub const KIND: i64 = 1;
pub const STRANGE: i64 = 2;
/// The total size every sheet of the home may render to.
pub const ALLOWANCE: i64 = 100_000;

/// Every sheet is of a kind its home draws.
pub struct Kinds;

impl WorthBoundChangeRule for Kinds {
    const NAME: &'static str = KINDS;
    const WATCH: &'static [Watch] = &[Watch::rows::<Sheet>()];
}

impl ::worth_query_decl::__macro::WorthDeclaration for Kinds {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Kinds {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Kinds>();
}

/// Every sheet of the table renders to at most the home's allowance.
pub struct Budget;

impl WorthBoundInvariant for Budget {
    const NAME: &'static str = BUDGET;
    type Entity = Sheet;

    fn prepare_scope(_: ChangedKey<'_, Sheet>) -> Scope<Sheet> {
        Scope::table()
    }
}

impl ::worth_query_decl::__macro::WorthDeclaration for Budget {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Budget {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Budget>();
}

worth_program! {
    pub struct Sheets;
    name: "sheet.program",
    version: 1,



    declare: [Kinds, Budget, Sheet, Render, Draw],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The rendering of a sheet of `size`: a pattern no two sizes share a
/// prefix of with zeros.
pub fn rendering(size: u32) -> Vec<u8> {
    (0..size)
        .map(|at| u8::try_from(at % 251).unwrap())
        .collect()
}

fn drawn(changes: &RuleChanges<'_>) -> Result<(), Violation> {
    for delta in changes.changed::<Sheet>()? {
        if delta.after.is_some_and(|sheet| sheet.kind != KIND) {
            return Err(Violation::new(FOREIGN));
        }
    }
    Ok(())
}

fn within(rows: ScopeRows<'_, Sheet>) -> Result<(), Violation> {
    let mut total = 0;
    for row in rows.iter() {
        total += i64::from(row.get(Sheet::SIZE)?);
    }
    match total > ALLOWANCE {
        true => Err(Violation::new("sheets over their budget").witness(Sheet::SIZE)),
        false => Ok(()),
    }
}

/// `builder` with the rendering producer and both rules bound.
pub fn bound(builder: HomeBuilder<Sheets>) -> HomeBuilder<Sheets> {
    builder
        .bind_producer::<Render>(|r, id| Ok(rendering(r.read_field(id, Sheet::SIZE)?)))
        .bind_changes::<Kinds>(drawn)
        .bind_invariant::<Budget>(|_, rows| within(rows))
}

pub fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key())
}

/// The home in directory `path`, opened as `mode` asks.
pub fn opened(path: &Path, mode: DirectoryMode) -> Home<Sheets> {
    bound(worth_query_open::HomeBuilder::<Sheets>::directory(
        path,
        mode,
        config(),
    ))
    .open()
    .unwrap()
    .0
}

/// A fresh home in memory.
pub fn ram() -> Home<Sheets> {
    bound(worth_query_open::HomeBuilder::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    ))
    .open()
    .unwrap()
    .0
}

pub fn sheet(size: u32) -> Sheet {
    Sheet {
        kind: KIND,
        size,
        drawing: None,
    }
}

/// Runs `ops` as one committed drawing on the session's branch, with the
/// commit's WAL position.
pub fn draw(session: &Session<Sheets>, ops: Vec<DrawOp>) -> Result<(DrawOut, u64), Error> {
    session
        .observe_publication(|session| {
            session
                .act(Draw {
                    ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
                })
                .map_err(worth_query_host::Error::from)
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .map(|(value, committed)| (value, committed.lsn()))
}

/// Previews `ops` as one drawing on the session's branch and inspects
/// the settled head.
pub fn preview<R>(
    session: &Session<Sheets>,
    ops: Vec<DrawOp>,
    inspect: impl FnOnce(DrawOut, &WorldRead<'_, Sheets>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .with(Draw {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        })
        .and_then(|staged| staged.into_inspected(inspect))
}

/// Previews `ops`, failing the test if a refused preview still inspects.
pub fn refused_preview(session: &Session<Sheets>, ops: Vec<DrawOp>) -> Error {
    preview(session, ops, |_, _| -> Result<(), Error> {
        panic!("a refused preview never inspects")
    })
    .unwrap_err()
}

/// Stages `bytes` for attachment under the session's custody.
pub fn upload(session: &Session<Sheets>, bytes: &[u8]) -> StagedBlobId {
    let mut writer = session.upload_blob().unwrap();
    writer.push(bytes).unwrap();
    writer.commit().unwrap()
}

/// What a row of the directory holds: its length and SHA-256.
pub type Print = Option<(u64, [u8; 32])>;

/// Every file and directory of a home, by relative path.
pub type Prints = BTreeMap<PathBuf, Print>;

/// Every file and directory under `root`, by relative path, with each
/// file's length and SHA-256.
pub fn fingerprint(root: &Path) -> Prints {
    image(root)
        .into_iter()
        .map(|(path, bytes)| {
            let relative = path.strip_prefix(root).unwrap().to_owned();
            let print = bytes.map(|bytes| {
                let length = u64::try_from(bytes.len()).unwrap();
                (length, Sha256::digest(&bytes).into())
            });
            (relative, print)
        })
        .collect()
}

/// Every counter of an operation that changes the media.
pub fn writes(counters: MediaCounterSnapshot) -> [u64; 8] {
    [
        counters.writes,
        counters.write_bytes,
        counters.full_syncs,
        counters.barrier_syncs,
        counters.namespace_syncs,
        counters.atomic_replaces,
        counters.truncations,
        counters.removals,
    ]
}

/// Runs `check` and asserts the home's directory and media saw no write.
pub fn untouched<T>(home: &Home<Sheets>, root: &Path, check: impl FnOnce() -> T) -> T {
    let (before, counted) = (
        fingerprint(root),
        writes(worth_query_ops::OpsHome::new(home).media_counters()),
    );
    let answer = check();
    assert_eq!(
        writes(worth_query_ops::OpsHome::new(home).media_counters()),
        counted
    );
    assert_eq!(fingerprint(root), before);
    answer
}

pub fn read_out(mut reader: worth_query_host::BlobReader) -> Vec<u8> {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut bytes).unwrap();
    bytes
}
