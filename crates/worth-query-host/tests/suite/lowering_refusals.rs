//! Declarations the host does not enforce yet refuse to open rather than
//! open with the law silently dropped: orbit relations, relation and group
//! naming schemes, split discriminators, keep-parent postures and more than
//! one continuity rule.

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

#[derive(WorthSchema)]
#[worth(relation = "lower.next", from = Face, to = Face, orbit)]
pub struct Next;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.plain", entity = Face, role = Role)]
pub struct PlainNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.split", entity = Face, role = Role, split(Side = Ordinal))]
pub struct SplitNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.kept", entity = Face, role = Role, on_split = keep_parent)]
pub struct KeptNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.merged", entity = Face, role = Role, on_merge = keep_parent)]
pub struct MergedNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.seams", relation = Adjacent, role = Role)]
pub struct SeamNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "lower.shells", group = Adjacent, role = Role, continuity(anchor, producer_role))]
pub struct ShellNames;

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
program!(Orbit, "lower.orbit_program", [Next], []);
program!(Split, "lower.split_program", [Adjacent], [SplitNames]);
program!(Kept, "lower.kept_program", [Adjacent], [KeptNames]);
program!(Merged, "lower.merged_program", [Adjacent], [MergedNames]);
program!(Seams, "lower.seams_program", [Adjacent], [SeamNames]);
program!(Shells, "lower.shells_program", [Adjacent], [ShellNames]);

fn open<P: WorthProgram>() -> Result<(), Error> {
    Home::<P>::open(RamMedia::new(&RamDisk::new()), config()).map(|_| ())
}

fn refused<P: WorthProgram>() -> (&'static str, &'static str) {
    match open::<P>() {
        Err(Error::Unsupported { item, why }) => (item, why),
        other => panic!("`{}` must refuse to open, got {other:?}", P::NAME),
    }
}

#[test]
fn a_plain_entity_naming_scheme_opens() {
    open::<Plain>().expect("a scheme the host enforces opens");
}

#[test]
fn an_orbit_relation_refuses_to_open_until_orbits_are_enforced() {
    let refusal = open::<Orbit>().expect_err("an orbit relation must refuse to open");
    assert!(
        matches!(&refusal, Error::Relational(inner) if matches!(&**inner, worth_relational::Error::Schema(why) if why.contains("orbit"))),
        "the relational schema refuses the unenforced orbit law, got {refusal:?}"
    );
}

#[test]
fn naming_schemes_with_split_discriminators_or_kept_parents_refuse_to_open() {
    assert_eq!(refused::<Split>().0, "lower.split");
    assert_eq!(refused::<Kept>().0, "lower.kept");
    assert_eq!(refused::<Merged>().0, "lower.merged");
}

#[test]
fn relation_and_group_naming_schemes_refuse_to_open() {
    assert_eq!(refused::<Seams>().0, "lower.seams");
    assert_eq!(refused::<Shells>().0, "lower.shells");
}
