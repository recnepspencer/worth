//! Display readings on a personal branch, including a cold restart with redo pending.

use std::io::Read;
use worth_query_decl::{
    encode_column, worth_program, BlobField, BranchAuthorization, EntityRef, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthNameRole, WorthNamingScheme, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Confined, EntityName, Error, HistoryStep, Home, NameSelection, PinnedSnapshot, RamDisk,
    RamMedia, Reading, ResolvedName, Run, Session,
};

use super::fixture::{config, principal, OWNER};

#[derive(WorthSchema)]
#[worth(entity = "sheet.face")]
pub struct Face {
    pub width: u32,
    pub height: u32,
    pub raster: Option<BlobField<Raster>>,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "sheet.raster")]
pub struct Raster {
    pixels: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "sheet.roles")]
#[repr(u16)]
pub enum Role {
    Panel = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "sheet.names", entity = Face, role = Role)]
pub struct Names;

#[derive(WorthAction)]
#[worth(action = "sheet.edit", writes(Face))]
pub struct Edit {}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "sheet.bounds")]
pub struct Bounds {
    right: u32,
    top: u32,
}

#[derive(WorthProducer)]
#[worth(producer = "sheet.outline", evaluation = fresh, output = Bounds, reads(Face),
        memo(Face::WIDTH, Face::HEIGHT))]
pub struct Outline;

worth_program! {
    pub struct Sheet;
    name: "sheet.display", entities: [Face], actions: [Edit], naming: [Names],
    producers: [Outline], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Selection = (EntityRef<Face>, EntityName);

fn open(disk: &RamDisk) -> Home<Sheet> {
    Home::open(RamMedia::new(disk), config()).unwrap().0
}

fn sheet(home: &Home<Sheet>) -> (Session<Sheet>, Vec<Selection>) {
    let s = home.session(principal(home, "designer", OWNER)).unwrap();
    let line = s.branches().create("personal").unwrap();
    s.branches().switch(line).unwrap();
    let (faces, _) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |draft| {
            (1..=6_u32)
                .map(|height| {
                    let face = draft.insert(Face {
                        width: 10,
                        height,
                        raster: None,
                    })?;
                    let (name, _) =
                        draft.name_entity(face, "sheet.names", &height.to_le_bytes())?;
                    Ok((face, name))
                })
                .collect::<Result<Vec<_>, Error>>()
        })
        .unwrap()
        .executed()
        .unwrap();
    (s, faces)
}

fn outline(
    reads: &Confined<'_, Sheet>,
    face: EntityRef<Face>,
    scale: u32,
) -> Result<Bounds, Error> {
    let width = reads.field(face, Face::WIDTH)?.present().unwrap();
    let height = reads.field(face, Face::HEIGHT)?.present().unwrap();
    Ok(Bounds {
        right: width * scale,
        top: height * scale,
    })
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
        let rows = [face.id()];
        let inputs = scale.to_le_bytes();
        let reading = Reading::of(&inputs).rows(&rows);
        let bounds = home
            .produce_persisted::<Outline>(pin, reading, |reads| {
                computed.push(i);
                outline(reads, face, scale)
            })
            .unwrap();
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

#[test]
fn display_misses_leave_the_authored_undo_and_redo_intact_across_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, faces) = sheet(&home);
    let who = s.principal();
    let line = s.branch().unwrap();
    let original = s.pin().unwrap().commit();
    let face = faces[0].0;
    s.act::<Edit, _>(Run::Fresh, face.id(), None, |w| {
        w.set(face, Face::WIDTH, 17)
    })
    .unwrap()
    .executed()
    .unwrap();
    let edited = s.pin().unwrap();
    let after_edit = s.expected_head().unwrap();
    let head = after_edit.head();
    assert_ne!(head, original);
    assert_eq!(display(&home, &edited, &faces, 17, 1), [0, 1, 2, 3, 4, 5]);
    assert!(display(&home, &edited, &faces, 17, 1).is_empty());
    assert_eq!(s.expected_head().unwrap(), after_edit);
    assert_eq!(
        s.history().undo().unwrap(),
        HistoryStep::At {
            line,
            head: original
        }
    );
    let pending = s.pin().unwrap();
    let after_undo = s.expected_head().unwrap();
    assert_eq!(s.history().redo_choices().unwrap(), [line]);
    assert_eq!(display(&home, &pending, &faces, 10, 2), [0, 1, 2, 3, 4, 5]);
    // Both doors must use the retained edit even while the session shows the original.
    let rows = [face.id()];
    let scale = 2_u32.to_le_bytes();
    let reading = Reading::of(&scale).rows(&rows);
    let old = edited
        .produce::<Outline>(reading, |r| outline(r, face, 2))
        .unwrap();
    assert_eq!(old, Bounds { right: 34, top: 2 });
    assert_eq!(display(&home, &edited, &faces, 17, 3), [0, 1, 2, 3, 4, 5]);
    assert!(display(&home, &pending, &faces, 10, 2).is_empty());
    assert_eq!(s.expected_head().unwrap(), after_undo);
    assert_eq!(s.history().redo_choices().unwrap(), [line]);
    drop((edited, pending, s));
    home.close().unwrap();
    drop(home);
    disk.crash();

    let home = open(&disk);
    let s = home.session(who).unwrap();
    s.branches().switch(line).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!((pin.branch(), pin.commit()), (line, original));
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert!(display(&home, &pin, &faces, 10, 2).is_empty());
    assert_eq!(s.history().redo().unwrap(), HistoryStep::At { line, head });
    let redone = s.pin().unwrap();
    let after_redo = s.expected_head().unwrap();
    assert_eq!(display(&home, &redone, &faces, 17, 2), [0]);
    assert!(display(&home, &redone, &faces, 17, 2).is_empty());
    assert!(display(&home, &redone, &faces, 17, 3).is_empty());
    assert_eq!(s.expected_head().unwrap(), after_redo);
    assert!(s.history().redo_choices().unwrap().is_empty());
}

#[test]
fn attaching_a_raster_is_an_edit_and_session_open_selects_the_current_field() {
    let home = open(&RamDisk::new());
    let (s, faces) = sheet(&home);
    let face = faces[0].0;
    let attach = |pixel| {
        let bytes = encode_column(&Raster {
            pixels: vec![pixel; 32_768],
        })
        .unwrap()
        .into_vec();
        let mut writer = s.blobs().writer().unwrap();
        writer.push(&bytes).unwrap();
        let ticket = writer.commit().unwrap();
        s.act::<Edit, _>(Run::Fresh, face.id(), None, |w| {
            w.attach_blob(face, Face::RASTER, ticket)
        })
        .unwrap()
        .executed()
        .unwrap();
        bytes
    };
    let first = attach(1);
    let held = s.pin().unwrap();
    let mut reader = s.blobs().open(face, Face::RASTER).unwrap().unwrap();
    let second = attach(2);
    let current = s.pin().unwrap();
    assert_ne!(held.commit(), current.commit());
    assert_ne!(
        held.row(face).unwrap().raster,
        current.row(face).unwrap().raster
    );
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, first);
    bytes.clear();
    s.blobs()
        .open(face, Face::RASTER)
        .unwrap()
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, second);
    s.history().undo().unwrap();
    assert_eq!(s.pin().unwrap().commit(), held.commit());
    assert_eq!(s.history().redo_choices().unwrap(), [held.branch()]);
    attach(3);
    assert_ne!(s.pin().unwrap().commit(), held.commit());
    assert_eq!(
        s.history().redo().unwrap_err().spec().code,
        "REL_NOTHING_TO_REDO"
    );
}
