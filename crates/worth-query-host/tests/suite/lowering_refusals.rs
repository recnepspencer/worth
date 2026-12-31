//! Supported entity naming schemes open successfully.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthEntity,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthProgram,
};
use worth_query_host::{Error, Home, RamDisk, RamMedia};

use super::fixture::config;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "lower.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "lower.ordinal", role = Role)]
pub struct Ordinal {
    pub index: u32,
}

#[derive(WorthEntity)]
#[worth(name = "lower.face")]
pub struct Face {
    pub label: BoundedString<32>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "lower.adjacent", from = Face, to = Face, no_self_edge)]
pub struct Adjacent;

#[derive(WorthNamingScheme)]
#[worth(name = "lower.plain", entity = Face, role = Role)]
pub struct PlainNames;

#[derive(WorthNamingScheme)]
#[worth(name = "lower.split", entity = Face, role = Role, split(Side = Ordinal))]
pub struct SplitNames;

macro_rules! program {
    ($name:ident, $persisted:literal, [$($relation:ty),*], [$($scheme:ty),*]) => {
        worth_program! {
            pub struct $name;
            name: $persisted, entities: [Face], relations: [$($relation),*],
            naming: [$($scheme),*],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    };
}

program!(Plain, "lower.plain_program", [Adjacent], [PlainNames]);
program!(Split, "lower.split_program", [Adjacent], [SplitNames]);
fn open<P: WorthProgram>() -> Result<(), Error> {
    Home::<P>::open(RamMedia::new(&RamDisk::new()), config()).map(|_| ())
}
#[test]
fn plain_and_splittable_entity_naming_schemes_open() {
    open::<Split>().expect("a declared typed split opens");
    open::<Plain>().expect("a scheme the host enforces opens");
}

#[test]
fn structural_closure_names_the_full_path_to_an_ordinary_input() {
    use worth_query_decl::{
        lowering::ProgramParts, EntityRef, ProgramDecl, WorthEntity, WorthProducer,
    };
    #[derive(WorthEntity)]
    #[worth(name = "stock.list", structural)]
    struct List {
        count: u64,
    }
    #[derive(WorthEntity)]
    #[worth(name="stock.line", disclosed_with=List)]
    struct Line {
        list: EntityRef<List>,
    }
    #[derive(worth_query_decl::WorthRecipe)]
    #[worth(name="stock.project", question = worth_query_decl::EntityRef<Line>, output=u64, reads(Line::LIST, Face::LABEL))]
    struct Project;
    #[derive(worth_query_decl::WorthRecipe)]
    #[worth(name="stock.sum", question = worth_query_decl::EntityRef<Line>, output=u64, reads(Line::LIST))]
    struct Sum;
    #[derive(worth_query_decl::WorthRecipe)]
    #[worth(name="stock.raw", question = worth_query_decl::EntityRef<Line>, output=String, reads(Line::LIST))]
    struct Raw;
    let parts = ProgramParts {
        entities: &[Line::ENTITY, Face::ENTITY, List::ENTITY],
        ..ProgramParts::EMPTY
    };
    let assemble = |decls| {
        ProgramDecl::assemble(
            "stock",
            1,
            &ProgramParts {
                producers: decls,
                ..parts
            },
        )
    };
    assemble(&[Sum::PRODUCER]).unwrap();
    let error = assemble(&[Project::PRODUCER]).unwrap_err().to_string();
    assert!(
        error.contains("stock.list -> stock.line -> stock.project -> lower.face"),
        "{error}"
    );
    let error = assemble(&[Raw::PRODUCER]).unwrap_err().to_string();
    assert!(
        error.contains("stock.list -> stock.line -> stock.raw")
            && error.contains("producer output"),
        "{error}"
    );
}

#[test]
fn a_label_never_addresses_an_owned_child() {
    use worth_query_decl::{lowering::ProgramParts, Label, ProgramDecl, WorthEntity};
    #[derive(WorthEntity)]
    #[worth(name = "stock.child", owned_by = Face, key = title)]
    struct Child {
        title: Label<16>,
    }
    let parts = ProgramParts {
        entities: &[Face::ENTITY, Child::ENTITY],
        ..ProgramParts::EMPTY
    };
    let error = ProgramDecl::assemble("stock", 1, &parts)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("a display label cannot address an owned child"),
        "{error}"
    );
}
