//! A drive program: folders and docs, a doc filed in a folder inheriting
//! the folder's grants, and what its readers produce and query.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthProducer,
    WorthQuery, WorthRelation, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "drive.folder")]
pub struct Folder {
    pub label: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(entity = "drive.doc")]
pub struct Doc {
    pub size: i64,
}

/// A doc filed in a folder: a grant on the folder covers what it files.
#[derive(WorthSchema)]
#[worth(relation = "drive.filed_in", from = Doc, to = Folder)]
pub struct FiledIn;

/// A doc's size as its reader sees it.
#[derive(WorthProducer)]
#[worth(producer = "drive.seen_size", evaluation = fresh, output = i64, reads(Doc::SIZE))]
pub struct SeenSize;

/// Every doc its reader may see.
#[derive(WorthQuery)]
#[worth(query = "drive.docs", from = Doc, public, order_by(size))]
pub struct Docs;

/// Files and sizes docs.
#[derive(WorthAction)]
#[worth(action = "drive.edit", writes(Folder, Doc, FiledIn))]
pub struct DriveEdit {}

worth_program! {
    pub struct Drive;
    name: "drive.core",
    version: 1,
    entities: [Folder, Doc],
    relations: [FiledIn],
    queries: [Docs],
    actions: [DriveEdit],
    producers: [SeenSize],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}
