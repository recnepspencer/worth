//! A drive program: folders and docs, a doc filed in a folder inheriting
//! the folder's grants, and what its readers produce and query.

use worth_query_decl::lowering::{Declares, Entity, NoRefusal, Query};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    WorthBinaryValue, WorthEntity, WorthQuery,
};
use worth_query_host::{Confined, Demanded, Draft, Error, Home, SnapshotRead};
use worth_query_open::HomeBuilder;

use super::{answered, config, RamDisk, RamMedia, TextKey, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "drive.folder")]
pub struct Folder {
    pub label: BoundedString<16>,
}

#[derive(WorthEntity)]
#[worth(name = "drive.doc", keyed = TextKey)]
pub struct Doc {
    pub size: i64,
}

/// A doc filed in a folder: a grant on the folder covers what it files.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "drive.filed_in", from = Doc, to = Folder)]
pub struct FiledIn;

/// A doc's size as its reader sees it, or -1 where they see none.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "drive.seen_size", question = EntityRef<Doc>, output = i64, reads(Doc::SIZE), memo = none)]
pub struct SeenSize;

/// Every doc its reader may see.
#[derive(WorthQuery)]
#[worth(name = "drive.docs", from = Doc, public, order_by(size))]
pub struct Docs;

fn drive_scope(raw: Option<u64>) -> ScopeKey {
    match raw {
        None => SCOPE,
        Some(0) => ScopeKey::DEFAULT,
        Some(n) => ScopeKey::__from_raw_storage(n),
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "drive.op")]
#[repr(u8)]
pub enum DriveOp {
    InsertFolder {
        scope: Option<u64>,
        label: BoundedString<16>,
    } = 1,
    InsertDoc {
        scope: Option<u64>,
        size: i64,
    } = 2,
    InsertDocKeyed {
        scope: Option<u64>,
        key: BoundedString<64>,
        size: i64,
    } = 3,
    InsertFiledDoc {
        scope: Option<u64>,
        folder: EntityRef<Folder>,
        size: i64,
    } = 4,
    InsertFiledDocKeyed {
        scope: Option<u64>,
        folder: EntityRef<Folder>,
        key: BoundedString<64>,
        size: i64,
    } = 5,
    SetDocSize {
        doc: EntityRef<Doc>,
        size: i64,
    } = 6,
    DeleteDoc {
        doc: EntityRef<Doc>,
    } = 7,
    DeleteFolder {
        folder: EntityRef<Folder>,
    } = 8,
    FileDoc {
        doc: EntityRef<Doc>,
        folder: EntityRef<Folder>,
    } = 9,
    UnfileDoc {
        doc: EntityRef<Doc>,
        folder: EntityRef<Folder>,
    } = 10,
    RefileDoc {
        doc: EntityRef<Doc>,
        from: EntityRef<Folder>,
        to: EntityRef<Folder>,
    } = 11,
    FileLastDocInFolder {
        folder_idx: u32,
    } = 12,
    ReadDocRow {
        doc: EntityRef<Doc>,
    } = 13,
    CountDocs = 14,
    OrderedIncrementDoc {
        doc: EntityRef<Doc>,
    } = 15,
    SetFolderLabel {
        folder: EntityRef<Folder>,
        label: BoundedString<16>,
    } = 16,
    OrderedReadDocSize {
        doc: EntityRef<Doc>,
    } = 17,
}

#[derive(Clone, Debug, Default, WorthBinaryValue)]
#[worth(name = "drive.ops")]
pub struct DriveOps {
    pub ops: Vec<DriveOp>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.drive_result",version=1,life=owner)]
pub struct DriveResult {
    pub folders: worth_query_decl::BoundedVec<EntityRef<Folder>, 4096>,
    pub docs: worth_query_decl::BoundedVec<EntityRef<Doc>, 4096>,
}

/// Files and sizes docs.
#[derive(worth_query_decl::WorthAction)]
#[worth(name = "drive.edit", writes(Folder, Doc, FiledIn))]
pub struct DriveEdit {
    pub batch: DriveOps,
}

impl<P> worth_query_host::InstalledAction<P> for DriveEdit
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<Entity, Folder>
        + Declares<Entity, Doc>
        + Declares<Query, Docs>
        + Declares<worth_query_decl::lowering::Relation, FiledIn>,
{
    type Made = DriveResult;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = DriveResult::default();
        for op in input.batch.ops {
            match op {
                DriveOp::InsertFolder { scope, label } => {
                    out.folders
                        .try_push(d.in_scope(drive_scope(scope)).insert(Folder { label })?)?;
                }
                DriveOp::InsertDoc { scope, size } => {
                    out.docs
                        .try_push(d.in_scope(drive_scope(scope)).insert(Doc { size })?)?;
                }
                DriveOp::InsertDocKeyed { scope, key, size } => {
                    let doc = d
                        .in_scope(drive_scope(scope))
                        .insert_keyed(&TextKey(key), Doc { size })?;
                    out.docs.try_push(doc)?;
                }
                DriveOp::InsertFiledDoc {
                    scope,
                    folder,
                    size,
                } => {
                    let doc = d.in_scope(drive_scope(scope)).insert(Doc { size })?;
                    d.relate::<FiledIn>(doc, folder)?;
                    out.docs.try_push(doc)?;
                }
                DriveOp::InsertFiledDocKeyed {
                    scope,
                    folder,
                    key,
                    size,
                } => {
                    let doc = d
                        .in_scope(drive_scope(scope))
                        .insert_keyed(&TextKey(key), Doc { size })?;
                    d.relate::<FiledIn>(doc, folder)?;
                    out.docs.try_push(doc)?;
                }
                DriveOp::SetDocSize { doc, size } => d.set(doc, Doc::SIZE, size)?,
                DriveOp::DeleteDoc { doc } => d.delete(doc)?,
                DriveOp::DeleteFolder { folder } => d.delete(folder)?,
                DriveOp::FileDoc { doc, folder } => d.relate::<FiledIn>(doc, folder)?,
                DriveOp::UnfileDoc { doc, folder } => d.unrelate::<FiledIn>(doc, folder)?,
                DriveOp::RefileDoc { doc, from, to } => {
                    d.unrelate::<FiledIn>(doc, from)?;
                    d.relate::<FiledIn>(doc, to)?;
                }
                DriveOp::FileLastDocInFolder { folder_idx } => {
                    let doc = *out.docs.last().expect("prior doc");
                    let folder = out.folders[folder_idx as usize];
                    d.relate::<FiledIn>(doc, folder)?;
                }
                DriveOp::ReadDocRow { doc } => {
                    let _ = d.get_row(doc)?;
                }
                DriveOp::CountDocs => {
                    let _ = d.query(Docs)?;
                }
                DriveOp::OrderedIncrementDoc { doc } => {
                    d.edit_ordered(
                        &[doc],
                        |read, &id| read.read_field(id, Doc::SIZE),
                        |stage, size| stage.set(doc, Doc::SIZE, size.unwrap() + 1),
                    )?;
                }
                DriveOp::SetFolderLabel { folder, label } => {
                    d.set(folder, Folder::LABEL, label)?;
                }
                DriveOp::OrderedReadDocSize { doc } => {
                    d.edit_ordered(
                        &[()],
                        |v, _| {
                            let _ = v.read_field(doc, Doc::SIZE)?;
                            Ok::<_, Error>(())
                        },
                        |_, _| Ok(()),
                    )?;
                }
            }
        }
        Ok(out)
    }
}

#[worth_query_host::action(name = "drive.seed_folders", writes(Folder, Doc, FiledIn))]
pub fn seed_drive(
    d: &mut Draft<'_, Drive, SeedDrive>,
    first: BoundedString<16>,
    second: BoundedString<16>,
    doc_size: Option<i64>,
) -> Result<(EntityRef<Folder>, EntityRef<Folder>, Option<EntityRef<Doc>>), Error> {
    let a = d.insert(Folder { label: first })?;
    let b = d.insert(Folder { label: second })?;
    let doc = match doc_size {
        Some(size) => {
            let doc = d.insert(Doc { size })?;
            d.relate::<FiledIn>(doc, a)?;
            Some(doc)
        }
        None => None,
    };
    Ok((a, b, doc))
}

#[worth_query_host::action(name = "drive.set_doc_size", writes(Doc::SIZE))]
pub fn set_doc_size(
    d: &mut Draft<'_, Drive, SetDocSize>,
    doc: EntityRef<Doc>,
    size: i64,
) -> Result<(), Error> {
    d.set(doc, Doc::SIZE, size)
}

#[worth_query_host::action(name = "drive.refile_doc", writes(FiledIn))]
pub fn refile_doc(
    d: &mut Draft<'_, Drive, RefileDoc>,
    doc: EntityRef<Doc>,
    from: EntityRef<Folder>,
    to: EntityRef<Folder>,
) -> Result<(), Error> {
    d.unrelate::<FiledIn>(doc, from)?;
    d.relate::<FiledIn>(doc, to)
}

#[worth_query_host::action(name = "drive.insert_doc", writes(Doc))]
pub fn insert_doc(d: &mut Draft<'_, Drive, InsertDoc>, size: i64) -> Result<EntityRef<Doc>, Error> {
    d.insert(Doc { size })
}

/// The same size, as another recipe passes it on.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "drive.relayed_size", question = EntityRef<Doc>, output = i64, uses(SeenSize))]
pub struct RelayedSize;

worth_program! {
    pub struct Drive;
    name: "drive.core",
    version: 1,
    declare: [
        Folder,
        Doc,
        DriveEdit,
        SeedDrive,
        SetDocSize,
        RefileDoc,
        InsertDoc,
        Docs,
        SeenSize,
        RelayedSize,
        FiledIn,
    ],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

/// For any program that has docs.
pub fn seen_size<P: Declares<Entity, Doc>, W>(
    c: &Confined<'_, P, W>,
    doc: &EntityRef<Doc>,
) -> Result<i64, Demanded<NoRefusal>> {
    Ok(c.get_row(*doc)?.map_or(-1, |doc| doc.size))
}

pub fn relay_size(
    c: &Confined<'_, Drive, RelayedSize>,
    doc: &EntityRef<Doc>,
) -> Result<i64, Demanded<NoRefusal>> {
    Ok(answered(c.ask::<SeenSize>(doc)?))
}

/// `builder` with the recipes the drive declares.
pub fn sized(builder: HomeBuilder<Drive>) -> HomeBuilder<Drive> {
    let home = builder.bind_recipe::<SeenSize>(seen_size);
    home.bind_recipe::<RelayedSize>(relay_size)
}

/// A drive on a fresh RAM disk, sizing docs with `size`.
pub fn drive_home(
    size: impl Fn(&Confined<'_, Drive, SeenSize>, &EntityRef<Doc>) -> Result<i64, Demanded<NoRefusal>>
        + Send
        + Sync
        + 'static,
) -> Home<Drive> {
    let home =
        worth_query_open::HomeBuilder::<Drive>::new(RamMedia::new(&RamDisk::new()), config());
    let home = home.bind_recipe::<SeenSize>(size);
    let home = home.bind_recipe::<RelayedSize>(relay_size);
    home.open().expect("the drive opens").0
}
