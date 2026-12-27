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
