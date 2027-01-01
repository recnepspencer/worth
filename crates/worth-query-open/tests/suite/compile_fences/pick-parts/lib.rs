#![forbid(unsafe_code)]
//! Imported declarations for host compile fences and program assembly.

use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, EntityRef, WorthEntity,
};

#[derive(WorthEntity)]
#[worth(name = "pick.part")]
pub struct Part {
    pub value: u64,
}

#[derive(WorthEntity)]
#[worth(name = "pick.face", disclosed_with = Part)]
pub struct Face {
    pub part: EntityRef<Part>,
    #[worth(public_projection)]
    pub area: u64,
}

#[derive(Clone, Copy, Eq, PartialEq, WorthNameRole)]
#[worth(name = "pick.role")]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "pick.names", entity = Face, role = Role)]
pub struct Names;

#[derive(WorthEntity)]
#[worth(name = "pick.imported", disclosed_with = Part)]
pub struct Imported {
    pub part: EntityRef<Part>,
    #[worth(on_broken = ask, standing = state)]
    pub face: worth_query_decl::NamedRef<Names>,
    pub state: worth_query_decl::NameStanding,
}

#[derive(WorthEntity)]
#[worth(name = "catalog.definition")]
pub struct Definition {
    #[worth(public_projection)]
    pub address: u32,
    #[worth(public_projection)]
    pub kind: u32,
    #[worth(public_projection)]
    pub revision: u32,
}
