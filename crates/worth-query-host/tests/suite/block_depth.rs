//! A rectangular block's authored dimensions and two end faces. Only the
//! known operands of a depth edit are needed, with no topology search.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, EntityRef, RebacPolicy, Scope, ScopeRows,
    Violation, WorthAction, WorthInvariant, WorthNameRole, WorthNamingScheme, WorthSchema,
};
use worth_query_host::{
    Acted, EntityId, Error, FsMedia, Home, NameSelection, ResolvedName, Run, Session, MAIN,
};

use super::fixture::{config, principal, refused_by, PlanPart, EDITOR};

#[derive(WorthSchema)]
#[worth(entity = "stock.block", owned_by = PlanPart, key = slot)]
pub struct Block {
    pub slot: u16,
    pub width: i64,
    pub length: i64,
    pub depth: i64,
    #[worth(derived = "width * length * depth")]
    pub volume: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "stock.face", owned_by = Block, key = top)]
pub struct Face {
    pub top: bool,
    pub z: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "stock.roles")]
#[repr(u16)]
pub enum Role {
    Top = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "stock.faces", entity = Face, role = Role)]
pub struct Faces;

pub struct OrderedCaps;

impl WorthInvariant for OrderedCaps {
    const NAME: &'static str = "stock.ordered_caps";
    type Entity = Face;

    fn prepare_scope(change: ChangedKey<'_, Face>) -> Scope<Face> {
        Scope::children_of(change.parent())
    }

    fn check(_: &Scope<Face>, faces: ScopeRows<'_, Face>) -> Result<(), Violation> {
        let (mut base, mut top) = (None, None);
        for face in faces.iter() {
            let z = face.get(Face::Z)?;
            if face.get(Face::TOP)? {
                top = Some(z);
            } else {
                base = Some(z);
            }
        }
        match (base, top) {
            (Some(low), Some(high)) if low < high => Ok(()),
            _ => Err(Violation::new("top must lie above base")),
        }
    }
}

#[derive(WorthAction)]
#[worth(action = "stock.edit", writes(PlanPart, Block, Face))]
pub struct Edit {}

worth_program! {
    pub struct Stock;
    name: "stock",
    entities: [PlanPart, Block, Face],
    rules: [OrderedCaps],
    actions: [Edit],
    naming: [Faces],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

struct Selection {
    block: EntityRef<Block>,
    base: EntityRef<Face>,
    top: EntityRef<Face>,
    name: [u8; 32],
}

fn create(s: &Session<Stock>) -> Selection {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        let part = d.insert(PlanPart { released: false })?;
        let stock = NewBlock {
            slot: 1,
            width: 40,
            length: 20,
            depth: 10,
        }
        .build()?;
        let block = d.insert_owned(part, stock)?;
        // An offset base makes a missed operand visible in the top position.
        let base = d.insert_owned(block, Face { top: false, z: 3 })?;
        let top = d.insert_owned(block, Face { top: true, z: 13 })?;
        let (name, _) = d.name_entity(top, "stock.faces", b"top")?;
        Ok(Selection {
            block,
            base,
            top,
            name: name.id().to_bytes(),
        })
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

impl Selection {
    fn extend(&self, s: &Session<Stock>, by: i64) -> Result<(), Error> {
        s.act::<Edit, _>(Run::Fresh, self.block.id(), None, |d| {
            d.edit_ordered(
                &[by],
                |view, &delta| {
                    let depth = view.field(self.block, Block::DEPTH)?.unwrap() + delta;
                    let base = view.field(self.base, Face::Z)?.unwrap();
                    Ok((depth, base + depth))
                },
                |stage, (depth, z)| {
                    stage.set(self.block, Block::DEPTH, depth)?;
                    stage.set(self.top, Face::Z, z)
                },
            )
        })
        .and_then(Acted::executed)
        .map(|_| ())
    }

    fn check(&self, s: &Session<Stock>, depth: i64, volume: i64) {
        let pin = s.pin().unwrap();
        let name = pin.verify_name(self.name).unwrap();
        assert_eq!(pin.name_of(self.top.id()).unwrap(), Some(name));
        assert_eq!(
            pin.resolve_name(name, NameSelection::Exact).unwrap(),
            ResolvedName::Exact(self.top.id())
        );
        let block = pin.row(self.block).unwrap();
        assert_eq!((block.width, block.length), (40, 20));
        assert_eq!((block.depth, block.volume), (depth, volume));
        let base = pin.row(self.base).unwrap();
        let top = pin.row(self.top).unwrap();
        assert_eq!((base.top, base.z), (false, 3));
        assert_eq!((top.top, top.z - base.z), (true, depth));
    }
}

fn reopen(path: std::ffi::OsString) {
    // Carry only the original selection across the process boundary.
    let mut input = std::io::stdin().lock();
    let mut id = || {
        let mut bytes = [0; EntityId::WIRE_BYTES];
        input.read_exact(&mut bytes).unwrap();
        EntityId::from_le_bytes(bytes)
    };
    let block = EntityRef::new(id()).unwrap();
    let base = EntityRef::new(id()).unwrap();
    let top = EntityRef::new(id()).unwrap();
    let mut name = [0; 32];
    input.read_exact(&mut name).unwrap();
    let selection = Selection {
        block,
        base,
        top,
        name,
    };
    let (home, report) = Home::<Stock>::open(FsMedia::open(path).unwrap(), config()).unwrap();
    assert!(!report.created);
    let (editor, _) = home.governance().find_principal(b"editor").unwrap();
    let s = home.session(editor).unwrap();
    selection.check(&s, 10, 8_000);
    assert_eq!(s.history().redo_choices().unwrap(), [MAIN]);
    s.history().redo().unwrap();
    selection.check(&s, 15, 12_000);
    assert!(s.history().redo_choices().unwrap().is_empty());
    drop(s);
    home.close().unwrap();
}

#[test]
fn named_top_follows_depth_through_undo_reopen_and_redo() {
    const CHILD: &str = "WORTH_BLOCK_REOPEN";
    if let Some(path) = std::env::var_os(CHILD) {
        reopen(path);
        // A filter matching zero tests must not count as a successful reopen.
        std::process::exit(42);
    }
    let scratch = std::env::temp_dir().join(format!("worth-block-{}", std::process::id()));
    std::fs::create_dir(&scratch).unwrap();
    let path = scratch.join("home");
    let (home, report) = Home::<Stock>::open(FsMedia::open(&path).unwrap(), config()).unwrap();
    assert!(report.created);
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let selection = create(&s);
    selection.check(&s, 10, 8_000);
    selection.extend(&s, 5).unwrap();
    selection.check(&s, 15, 12_000);

    let before = s.pin().unwrap().commit();
    refused_by(
        selection.extend(&s, -15),
        OrderedCaps::NAME,
        "top must lie above base",
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    selection.check(&s, 15, 12_000);
    s.history().undo().unwrap();
    selection.check(&s, 10, 8_000);
    assert_eq!(s.history().redo_choices().unwrap(), [MAIN]);
    drop(s);
    home.close().unwrap();
    drop(home);

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "suite::block_depth::named_top_follows_depth_through_undo_reopen_and_redo",
        ])
        .env(CHILD, &path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for id in [
        selection.block.id(),
        selection.base.id(),
        selection.top.id(),
    ] {
        input.write_all(&id.to_le_bytes()).unwrap();
    }
    input.write_all(&selection.name).unwrap();
    drop(input);
    assert_eq!(child.wait().unwrap().code(), Some(42));
    std::fs::remove_dir_all(scratch).unwrap();
}
