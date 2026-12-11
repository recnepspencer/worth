//! Declarations the host does not enforce yet refuse to open rather than
//! open with the law silently dropped (assembly refuses the naming ones, so
//! the home never lowers them): orbit relations, relation and group
//! naming schemes, split discriminators, keep-parent postures, more than
//! one continuity rule and relation validity windows.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, Timestamp,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthProgram, WorthSchema,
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

/// An identified edge valid only within a window, which no commit or read
/// of the spine decides yet.
#[derive(WorthSchema)]
#[worth(relation = "lower.bordered", from = Face, to = Face, identifiable,
        valid_from = since, expires_at = until)]
pub struct Bordered {
    pub since: Timestamp,
    pub until: Option<Timestamp>,
}

/// The same edge without a window.
#[derive(WorthSchema)]
#[worth(relation = "lower.bordering", from = Face, to = Face, identifiable)]
pub struct Bordering {
    pub since: Timestamp,
    pub until: Option<Timestamp>,
}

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
program!(Windowed, "lower.windowed_program", [Bordered], []);
program!(Unwindowed, "lower.unwindowed_program", [Bordering], []);

fn open<P: WorthProgram>() -> Result<(), Error> {
    Home::<P>::open(RamMedia::new(&RamDisk::new()), config()).map(|_| ())
}

/// The scheme assembly refuses, and why: `P::declaration()` refuses a
/// program the host could not open, so it never reaches lowering.
fn refused<P: WorthProgram>() -> (String, String) {
    let refusal = open::<P>().expect_err("a scheme the host does not enforce refuses to open");
    let Error::Declaration(inner) = refusal else {
        panic!(
            "`{}` must refuse its scheme as a declaration, got {refusal:?}",
            P::NAME
        )
    };
    let worth_query_decl::Error::InvalidDeclaration { item, reason } = *inner else {
        panic!(
            "`{}` must refuse its scheme as invalid, got {inner:?}",
            P::NAME
        )
    };
    (item, reason)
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
    let (item, why) = refused::<Split>();
    assert_eq!(item, "lower.split");
    assert!(
        why.contains("split discriminators are not lowered"),
        "{why}"
    );
    for (scheme, (item, why)) in [
        ("lower.kept", refused::<Kept>()),
        ("lower.merged", refused::<Merged>()),
    ] {
        assert_eq!(item, scheme);
        assert!(why.contains("other than mint_new"), "{why}");
    }
}

#[test]
fn relation_and_group_naming_schemes_refuse_to_open() {
    for (scheme, (item, why)) in [
        ("lower.seams", refused::<Seams>()),
        ("lower.shells", refused::<Shells>()),
    ] {
        assert_eq!(item, scheme);
        assert!(why.contains("only entity naming schemes"), "{why}");
    }
}

#[test]
fn a_relation_validity_window_refuses_to_open_until_the_spine_decides_it() {
    open::<Unwindowed>().expect("the same edge without a window opens");
    let refusal = open::<Windowed>().expect_err("a validity window must refuse to open");
    assert!(
        matches!(
            &refusal,
            Error::Unsupported { item: "lower.bordered", why } if why.contains("validity window")
        ),
        "{refusal:?}"
    );
}
