//! Display readings on a personal branch, including a cold restart with redo pending.

use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::io::Read;
use std::path::Path;
use worth_query_decl::lowering::encode_column;
use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthBinaryValue, WorthEntity, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{
    BranchHead, BranchId, CommitId, Draft, EntityName, Error, HistoryStep, Home, NameSelection,
    PinnedSnapshot, ResolvedName, Run, Session, SnapshotRead, StagedBlobId,
};
use worth_query_open::{FsMedia, Media, OpenReport, RamDisk, RamMedia};
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

use super::fixture::{config, directory, principal, OWNER};

#[derive(WorthEntity)]
#[worth(name = "sheet.face")]
pub struct Face {
    pub width: u32,
    pub height: u32,
    pub raster: Option<BlobField<Raster>>,
}

#[derive(WorthBinaryValue)]
#[worth(name = "sheet.raster")]
pub struct Raster {
    pixels: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "sheet.roles")]
#[repr(u16)]
pub enum Role {
    Panel = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "sheet.names", entity = Face, role = Role)]
pub struct Names;

#[worth_query_host::action(name = "sheet.seed_faces", writes(Face))]
pub fn seed_faces(draft: &mut Draft<'_, Sheet, SeedFaces>) -> Result<Vec<Selection>, Error> {
    (1..=6_u32)
        .map(|height| {
            let face = draft.insert(Face {
                width: 10,
                height,
                raster: None,
            })?;
            let (name, _) = draft.name_entity(face, "sheet.names", &height.to_le_bytes())?;
            Ok((face, name))
        })
        .collect::<Result<Vec<_>, Error>>()
}

#[worth_query_host::action(name = "sheet.attach_raster", subject = face, writes(Face::RASTER))]
pub fn attach_raster(
    w: &mut Draft<'_, Sheet, AttachRaster>,
    face: EntityRef<Face>,
    ticket: worth_query_decl::InlineBytes<128>,
) -> Result<(), Error> {
    let ticket: StagedBlobId =
        worth_value::decode_admitted(ticket.as_bytes(), worth_value::DecodeBudget::STORED)
            .map_err(|_| Error::release_unavailable())?;
    w.attach_blob(face, Face::RASTER, ticket)
}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "sheet.bounds")]
pub struct Bounds {
    right: u32,
    top: u32,
}

/// A face, drawn so many times as large.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "sheet.scaled")]
pub struct Scaled {
    face: EntityRef<Face>,
    by: u32,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "sheet.outline", question = Scaled, output = Bounds, memo(Face::WIDTH, Face::HEIGHT), reads(Face::{WIDTH, HEIGHT}))]
pub struct Outline;

#[worth_query_host::action(name = "sheet.display.set_face_width", writes(Face::WIDTH))]
pub fn set_face_width(
    d: &mut worth_query_host::Draft<'_, Sheet, SetFaceWidth>,
    row: worth_query_decl::EntityRef<Face>,
    value: u32,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Face::WIDTH, value)
}

worth_program! {
    pub struct Sheet;
    name: "sheet.display",

    declare: [Face, SeedFaces, AttachRaster, Names, Outline, SetFaceWidth],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Selection = (EntityRef<Face>, EntityName);

fn open(disk: &RamDisk) -> Home<Sheet> {
    opened(RamMedia::new(disk)).0
}

fn opened(media: impl Media + 'static) -> (Home<Sheet>, OpenReport) {
    let home = worth_query_open::HomeBuilder::<Sheet>::new(media, config()).bind_recipe::<Outline>(
        |reads, scaled| {
            let right = reads.field(scaled.face, Face::WIDTH)?.present();
            let top = reads.field(scaled.face, Face::HEIGHT)?.present();
            Ok(Bounds {
                right: right.unwrap() * scaled.by,
                top: top.unwrap() * scaled.by,
            })
        },
    );
    home.open().unwrap()
}

fn sheet(home: &Home<Sheet>) -> (Session<Sheet>, Vec<Selection>) {
    let s = home.session(principal(home, "designer", OWNER)).unwrap();
    let line = s.branches().create("personal").unwrap();
    s.branches().switch(line).unwrap();
    let (faces, _) = s.act(Run::fresh(SeedFaces {})).unwrap().executed().unwrap();
    (s, faces)
}

/// Observe actual computations, including misses that go through both memo tiers.
fn display(
    home: &Home<Sheet>,
    pin: &PinnedSnapshot<Sheet>,
    faces: &[Selection],
    first_width: u32,
    scale: u32,
) -> Vec<usize> {
    let mut computed = Vec::new();
    for (i, &(face, name)) in faces.iter().enumerate() {
        assert_eq!(pin.name_of(face.id()).unwrap(), Some(name));
        assert_eq!(
            pin.resolve_name(name, NameSelection::Exact).unwrap(),
            ResolvedName::Exact(face.id())
        );
        let width = if i == 0 { first_width } else { 10 };
        assert_eq!(pin.row(face).unwrap().width, width);
        let scaled = Scaled { face, by: scale };
        let ask = || home.save::<Outline>(pin, scaled).unwrap();
        let (bounds, ran) = runs::<_, Outline, _>(home, pin, ask);
        computed.extend((ran > 0).then_some(i));
        assert_eq!(
            bounds,
            Bounds {
                right: width * scale,
                top: (i as u32 + 1) * scale
            }
        );
    }
    computed
}

fn check_history(s: &Session<Sheet>, expected: BranchHead, redo: &[BranchId]) {
    assert_eq!(s.branch_head().unwrap(), expected);
    assert_eq!(s.history().futures(&expected).unwrap(), redo);
}

fn display_edit_then_undo(
    home: &Home<Sheet>,
    scale: u32,
) -> (Session<Sheet>, Vec<Selection>, PinnedSnapshot<Sheet>) {
    let (s, faces) = sheet(home);
    let line = s.current_branch().unwrap();
    let original = s.pin().unwrap().commit();
    let face = faces[0].0;
    s.act(Run::fresh(SetFaceWidth {
        row: face,
        value: 17,
    }))
    .unwrap()
    .executed()
    .unwrap();
    let edited = s.pin().unwrap();
    let after_edit = s.branch_head().unwrap();
    let head = after_edit.head();
    assert_ne!(head, original);
    assert_eq!(edited.commit(), head);
    assert!(s.history().futures(&after_edit).unwrap().is_empty());
    assert_eq!(
        display(home, &edited, &faces, 17, scale),
        [0, 1, 2, 3, 4, 5]
    );
    check_history(&s, after_edit, &[]);
    assert!(display(home, &edited, &faces, 17, scale).is_empty());
    check_history(&s, after_edit, &[]);
    assert_eq!(
        s.history().undo(&s.branch_head().unwrap()).unwrap(),
        HistoryStep::Moved {
            line,
            selected: true,
            head: s.branch_head().unwrap()
        }
    );
    assert_eq!(s.pin().unwrap().commit(), original);
    (s, faces, edited)
}

fn check_retained_edit(edited: &PinnedSnapshot<Sheet>, face: EntityRef<Face>) {
    let old = edited.once::<Outline>(Scaled { face, by: 2 }).unwrap();
    assert_eq!(old, Bounds { right: 34, top: 2 });
}

#[test]
fn display_misses_leave_the_authored_undo_and_redo_intact_across_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, faces, edited) = display_edit_then_undo(&home, 1);
    let who = s.principal();
    let line = s.current_branch().unwrap();
    let head = edited.commit();
    let pending = s.pin().unwrap();
    let original = pending.commit();
    let after_undo = s.branch_head().unwrap();
    assert_eq!(s.history().futures(&after_undo).unwrap(), [line]);
    assert_eq!(display(&home, &pending, &faces, 10, 2), [0, 1, 2, 3, 4, 5]);
    // Both doors must use the retained edit even while the session shows the original.
    check_retained_edit(&edited, faces[0].0);
    assert_eq!(display(&home, &edited, &faces, 17, 3), [0, 1, 2, 3, 4, 5]);
    assert!(display(&home, &pending, &faces, 10, 2).is_empty());
    check_history(&s, after_undo, &[line]);
    drop((edited, pending, s));
    home.close().unwrap();
    drop(home);
    disk.crash();

    let home = open(&disk);
    let s = home.session(who).unwrap();
    s.branches().switch(line).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!((pin.branch(), pin.commit()), (line, original));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert!(display(&home, &pin, &faces, 10, 2).is_empty());
    assert_eq!(
        s.history().redo(&s.branch_head().unwrap()).unwrap(),
        HistoryStep::Moved {
            line,
            head: s.branch_head().unwrap(),
            selected: true
        }
    );
    let redone = s.pin().unwrap();
    assert_eq!(redone.commit(), head);
    let after_redo = s.branch_head().unwrap();
    assert_eq!(display(&home, &redone, &faces, 17, 2), [0]);
    assert!(display(&home, &redone, &faces, 17, 2).is_empty());
    assert!(display(&home, &redone, &faces, 17, 3).is_empty());
    check_history(&s, after_redo, &[]);
}

fn first_display_after_undo(path: &Path) -> Vec<u8> {
    let (home, report) = opened(FsMedia::open(path).unwrap());
    assert!(report.created);
    let (s, faces, edited) = display_edit_then_undo(&home, 2);
    let pending = s.pin().unwrap();
    let line = edited.branch();
    let after_undo = s.branch_head().unwrap();
    assert_eq!(after_undo.head(), pending.commit());
    assert_eq!(s.history().futures(&after_undo).unwrap(), [line]);
    // Same scale and rows as the edit. Only the first face changed on undo.
    assert_eq!(display(&home, &pending, &faces, 10, 2), [0]);
    check_history(&s, after_undo, &[line]);
    // Read the retained pin without replacing the persisted reading before close.
    check_retained_edit(&edited, faces[0].0);
    check_history(&s, after_undo, &[line]);

    // Pass only the authored identities, never output or memo state.
    let mut input = pending.commit().to_bytes().to_vec();
    input.extend(edited.commit().to_bytes());
    for (face, name) in faces {
        input.extend(face.id().to_le_bytes());
        input.extend(name.id().to_bytes());
    }
    drop((edited, pending, s));
    home.close().unwrap();
    input
}

fn cold_display_and_redo(path: &Path, input: &mut dyn Read) {
    let original = CommitId::from_bytes(directory::read(input));
    let head = CommitId::from_bytes(directory::read(input));
    let (home, report) = opened(FsMedia::open(path).unwrap());
    assert!(!report.created);
    let (who, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"designer")
        .unwrap();
    let s = home.session(who).unwrap();
    let line = s.branches().lookup("personal").unwrap();
    s.branches().switch(line).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!((pin.branch(), pin.commit()), (line, original));
    let faces: Vec<Selection> = (0..6)
        .map(|_| {
            let id = EntityId::from_le_bytes(directory::read(input));
            let name = pin.verify_name(directory::read(input)).unwrap();
            (EntityRef::new(id).unwrap(), name)
        })
        .collect();
    let pending = s.branch_head().unwrap();
    assert_eq!(pending.head(), original);
    assert_eq!(s.history().futures(&pending).unwrap(), [line]);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert!(display(&home, &pin, &faces, 10, 2).is_empty());
    check_history(&s, pending, &[line]);

    assert_eq!(
        s.history().redo(&s.branch_head().unwrap()).unwrap(),
        HistoryStep::Moved {
            line,
            head: s.branch_head().unwrap(),
            selected: true
        }
    );
    let redone = s.pin().unwrap();
    assert_eq!(redone.commit(), head);
    assert_eq!((redone.branch(), redone.commit()), (line, head));
    let after_redo = s.branch_head().unwrap();
    assert_eq!(after_redo.head(), head);
    assert!(s.history().futures(&after_redo).unwrap().is_empty());
    assert_eq!(display(&home, &redone, &faces, 17, 2), [0]);
    check_history(&s, after_redo, &[]);
    assert!(display(&home, &redone, &faces, 17, 2).is_empty());
    check_history(&s, after_redo, &[]);
    drop((pin, redone, s));
    home.close().unwrap();
}

#[test]
fn first_display_after_undo_is_reused_in_a_fresh_process_before_redo() {
    directory::reopen(
        "suite::display_history::first_display_after_undo_is_reused_in_a_fresh_process_before_redo",
        first_display_after_undo,
        cold_display_and_redo,
    );
}

mod attachments;
