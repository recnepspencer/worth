//! Supported entity naming schemes open successfully.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthNameDiscriminator,
    WorthNameRole, WorthNamingScheme, WorthProgram, WorthSchema,
};
use worth_query_host::{Error, Home, RamDisk, RamMedia};

use super::fixture::config;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "lower.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "lower.ordinal", role = Role)]
pub struct Ordinal {
    pub index: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "lower.face")]
pub struct Face {
    pub label: BoundedString<32>,
}

#[derive(WorthSchema)]
#[worth(relation = "lower.adjacent", from = Face, to = Face, no_self_edge)]
pub struct Adjacent;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.plain", entity = Face, role = Role)]
pub struct PlainNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.split", entity = Face, role = Role, split(Side = Ordinal))]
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
    use worth_query_decl::{EntityRef, ProgramDecl, ProgramParts, WorthEntity, WorthProducer};
    #[derive(WorthSchema)]
    #[worth(entity = "stock.list", structural)]
    struct List {
        count: u64,
    }
    #[derive(WorthSchema)]
    #[worth(entity="stock.line", disclosed_with=List)]
    struct Line {
        list: EntityRef<List>,
    }
    #[derive(WorthProducer)]
    #[worth(producer="stock.project", evaluation=fresh, output=u64, reads(Line::LIST, Face::LABEL))]
    struct Project;
    #[derive(WorthProducer)]
    #[worth(producer="stock.sum", evaluation=fresh, output=u64, reads(Line::LIST))]
    struct Sum;
    #[derive(WorthProducer)]
    #[worth(producer="stock.raw", evaluation=fresh, output=String, reads(Line::LIST))]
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
    use worth_query_decl::{Label, ProgramDecl, ProgramParts, WorthEntity};
    #[derive(WorthSchema)]
    #[worth(entity = "stock.child", owned_by = Face, key = title)]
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
