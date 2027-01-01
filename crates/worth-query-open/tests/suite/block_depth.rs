//! A rectangular block's authored dimensions and two end faces. Only the
//! known operands of a depth edit are needed, with no topology search.

use std::io::Read;
use std::path::Path;
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, worth_program,
    BranchAuthorization, EntityId, EntityRef, RebacPolicy, Scope, ScopeRows, Violation,
    WorthEntity,
};
use worth_query_host::{Draft, Error, NameSelection, ResolvedName, Session, MAIN};
use worth_query_open::FsMedia;

use super::fixture::{config, directory, principal, refused_by, PlanPart, EDITOR};

#[derive(WorthEntity)]
#[worth(name = "stock.block", owned_by = PlanPart, key = slot)]
pub struct Block {
    pub slot: u16,
    pub width: i64,
    pub length: i64,
    pub depth: i64,
    #[worth(derived = "width * length * depth")]
    pub volume: i64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.face", owned_by = Block, key = top)]
pub struct Face {
    pub top: bool,
    pub z: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "stock.roles")]
#[repr(u16)]
pub enum Role {
    Top = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "stock.faces", entity = Face, role = Role)]
pub struct Faces;

pub struct OrderedCaps;

impl ::worth_query_decl::__macro::WorthDeclaration for OrderedCaps {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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

#[worth_query_host::action(ephemeral, name = "stock.create_block", writes(PlanPart, Block, Face))]
pub fn create_block(d: &mut Draft<'_, Stock, CreateBlock>) -> Result<Selection, Error> {
    let part = d.insert(PlanPart { released: false })?;
    let stock = NewBlock {
        slot: 1,
        width: 40,
        length: 20,
        depth: 10,
    };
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
}

#[worth_query_host::action(
    name = "stock.extend_block",
    subject = block,
    writes(Block, Face)
)]
pub fn extend_block(
    d: &mut Draft<'_, Stock, ExtendBlock>,
    block: EntityRef<Block>,
    base: EntityRef<Face>,
    top: EntityRef<Face>,
    by: i64,
) -> Result<(), Error> {
    d.edit_ordered(
        &[by],
        |view, &delta| {
            let depth = view.read_field(block, Block::DEPTH)?.unwrap() + delta;
            let base_z = view.read_field(base, Face::Z)?.unwrap();
            Ok((depth, base_z + depth))
        },
        |stage, (depth, z)| {
            stage.set(block, Block::DEPTH, depth)?;
            stage.set(top, Face::Z, z)
        },
    )
}

worth_program! {
    pub struct Stock;
    name: "stock",


    declare: [OrderedCaps, PlanPart, Block, Face, CreateBlock, ExtendBlock, Faces],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub struct Selection {
    block: EntityRef<Block>,
    base: EntityRef<Face>,
    top: EntityRef<Face>,
    name: [u8; 32],
}

fn create(s: &Session<Stock>) -> Selection {
    s.act_ephemeral(CreateBlock {}).unwrap()
}

impl Selection {
    fn extend(&self, s: &Session<Stock>, by: i64) -> Result<(), Error> {
        s.act(ExtendBlock {
            block: self.block,
            base: self.base,
            top: self.top,
            by,
        })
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

fn reopen(path: &Path, input: &mut dyn Read) {
    // Carry only the original selection across the process boundary.
    let mut id = || EntityId::from_le_bytes(directory::read(input));
    let block = EntityRef::new(id()).unwrap();
    let base = EntityRef::new(id()).unwrap();
    let top = EntityRef::new(id()).unwrap();
    let name = directory::read(input);
    let selection = Selection {
        block,
        base,
        top,
        name,
    };
    let (home, report) =
        worth_query_open::HomeBuilder::<Stock>::new(FsMedia::open(path).unwrap(), config())
            .open()
            .unwrap();
    assert!(!report.created);
    let (editor, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"editor")
        .unwrap();
    let s = home.session(editor).unwrap();
    selection.check(&s, 10, 8_000);
    assert_eq!(
        s.history()
            .futures(&s.branch_head().unwrap())
            .unwrap()
            .iter()
            .map(|o| o.line())
            .collect::<Vec<_>>(),
        [MAIN]
    );
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    selection.check(&s, 15, 12_000);
    assert!(s
        .history()
        .futures(&s.branch_head().unwrap())
        .unwrap()
        .is_empty());
    drop(s);
    home.close().unwrap();
}

fn prepare(path: &Path) -> Vec<u8> {
    let (home, report) =
        worth_query_open::HomeBuilder::<Stock>::new(FsMedia::open(path).unwrap(), config())
            .open()
            .unwrap();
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
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    selection.check(&s, 10, 8_000);
    assert_eq!(
        s.history()
            .futures(&s.branch_head().unwrap())
            .unwrap()
            .iter()
            .map(|o| o.line())
            .collect::<Vec<_>>(),
        [MAIN]
    );
    drop(s);
    home.close().unwrap();
    drop(home);

    let mut input = Vec::new();
    for id in [
        selection.block.id(),
        selection.base.id(),
        selection.top.id(),
    ] {
        input.extend(id.to_le_bytes());
    }
    input.extend(selection.name);
    input
}

#[test]
fn named_top_follows_depth_through_undo_reopen_and_redo() {
    directory::reopen(
        "suite::block_depth::named_top_follows_depth_through_undo_reopen_and_redo",
        prepare,
        reopen,
    );
}
