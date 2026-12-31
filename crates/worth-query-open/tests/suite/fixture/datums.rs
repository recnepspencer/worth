//! The release branch requires every datum to resolve. Work branches
//! deliberately allow broken picks.
use super::{config, principal, OWNER};
use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, Contains, Declares, Producer, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NameStanding, NamedRef, RebacPolicy,
    WorthAction, WorthBranch, WorthEntity, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthProgram,
};
use worth_query_host::{
    Acted, BranchId, Draft, EntityName, Error, Home, Run, Session, SnapshotRead,
};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::Picked;

#[derive(WorthEntity)]
#[worth(name = "pick.model")]
pub struct Model {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "pick.face", disclosed_with = Model)]
pub struct Face {
    pub model: EntityRef<Model>,
    #[worth(public_projection)]
    pub area: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "pick.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "pick.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "pick.faces", entity = Face, role = Role, split(Side = Side))]
pub struct Faces;

#[derive(WorthNamingScheme)]
#[worth(name = "pick.edges", entity = Face, role = Role, split(Side = Side))]
pub struct Edges;

#[derive(WorthEntity)]
#[worth(name = "pick.datum", disclosed_with = Model)]
pub struct Datum {
    pub model: EntityRef<Model>,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(WorthEntity)]
#[worth(name = "pick.anchor", disclosed_with = Model)]
pub struct Anchor {
    pub model: EntityRef<Model>,
    #[worth(on_broken = clear, standing = state)]
    pub target: Option<NamedRef<Faces>>,
    pub state: Option<NameStanding>,
}

#[derive(WorthEntity)]
#[worth(name = "pick.usage", disclosed_with = Model, via = assembly)]
pub struct Usage {
    pub assembly: EntityRef<Model>,
    #[worth(link = Uses)]
    pub part: EntityRef<Model>,
    #[worth(within = part, on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "pick.uses", from = Usage, to = Model, max_out = 1, on_delete = block, target_ability = Read)]
pub struct Uses;

#[derive(worth_query_decl::WorthQuery)]
#[worth(name = "pick.usages", from = Usage, public, select(state))]
pub struct Usages;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "pick.studies_part", from = Study, to = Model, max_out = 1, on_delete = block, target_ability = Read)]
pub struct StudiesPart;

#[derive(WorthEntity)]
#[worth(name = "pick.study", disclosed_with = Model, via = model)]
pub struct Study {
    pub model: EntityRef<Model>,
    #[worth(link = StudiesPart)]
    pub part: EntityRef<Model>,
    #[worth(within = part, on_broken = block(StudyReferences), standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "pick.study_references")]
pub struct StudyReferences;

pub struct StudyRelease;
impl ::worth_query_decl::__macro::WorthDeclaration for StudyRelease {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for StudyRelease {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "pick.studies",
        &[BranchGateDecl::reference::<StudyReferences>()],
        &[],
    );
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "pick.inspect", question = EntityRef<Usage>, output = u64, reads(Usage::{ASSEMBLY, PART, TARGET, STATE}, Face::MODEL, Model::REVISION), names(Faces), memo = none)]
pub struct Inspect;

#[derive(WorthAction)]
#[worth(
    name = "pick.edit",
    writes(Model, Face, Datum, Anchor, Usage, Uses, Study, StudiesPart)
)]
pub struct Edit {}

#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "pick.resolve")]
pub struct Resolve;

pub struct Release;
impl ::worth_query_decl::__macro::WorthDeclaration for Release {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Release {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "pick.release",
        &[BranchGateDecl::reference::<Resolve>()],
        &[],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Release)]
pub struct Main;

worth_query_decl::worth_part! {
    pub struct Geometry;
    declare: [Model, Face, Datum, Anchor, Usage, Faces, Edges, Usages, Inspect, Uses],
}

worth_program! {
    pub struct Picks;
    name: "pick", parts: [Geometry],


    declare: [Release, StudyRelease, Main, Study, Edit, StudiesPart],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn open(disk: &RamDisk) -> Home<Picks> {
    inspecting(worth_query_open::HomeBuilder::new(
        RamMedia::new(disk),
        config(),
    ))
    .open()
    .unwrap()
    .0
}

/// `home` with the recipe for [`Inspect`].
pub fn inspecting<P>(home: HomeBuilder<P>) -> HomeBuilder<P>
where
    P: WorthProgram + Declares<Producer, Inspect> + Contains<Geometry>,
{
    home.bind_recipe::<Inspect>(|c, usage| {
        Ok(match c.part::<Geometry>().picked(*usage, Usage::TARGET)? {
            Picked::Holder(face) => held_by(face),
            Picked::Choose(pieces) => pieces.len() as u64,
            Picked::Gone | Picked::Cleared | Picked::Withheld => 0,
        })
    })
}

/// What [`Inspect`] answers about a usage whose pick `face` alone holds.
pub fn held_by(face: EntityRef<Face>) -> u64 {
    face.id().slot() + 1000
}

pub fn edit<T>(
    s: &Session<Picks>,
    mut f: impl FnMut(&mut Draft<'_, Picks, Edit>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

pub struct Drawing {
    pub model: EntityRef<Model>,
    pub root: EntityRef<Face>,
    pub left: EntityRef<Face>,
    pub right: EntityRef<Face>,
    pub parent: EntityName,
    pub datum: EntityRef<Datum>,
    pub branch: BranchId,
}

pub fn drawing(home: &Home<Picks>) -> (Session<Picks>, Drawing) {
    let s = home.session(principal(home, "designer", OWNER)).unwrap();
    let (model, root, left, right, parent, datum) = edit(&s, |d| {
        let model = d.insert(Model { revision: 0 })?;
        let root = d.insert(Face { model, area: 10 })?;
        let left = d.insert(Face { model, area: 6 })?;
        let right = d.insert(Face { model, area: 4 })?;
        let parent = d.name_entity(root, "pick.faces", b"root")?.0;
        let target = d.named::<Faces>(root)?;
        let datum = d.insert(NewDatum { model, target }.build()?)?;
        Ok((model, root, left, right, parent, datum))
    })
    .unwrap();
    let branch = s.branches().create("drawing").unwrap();
    s.branches().switch(branch).unwrap();
    (
        s,
        Drawing {
            model,
            root,
            left,
            right,
            parent,
            datum,
            branch,
        },
    )
}

impl Drawing {
    pub fn split(&self, s: &Session<Picks>) -> Vec<EntityName> {
        edit(s, |d| {
            d.split_entity::<Faces, _>(
                self.parent,
                Role::Side,
                &[
                    (Side { index: 1 }, self.left),
                    (Side { index: 2 }, self.right),
                ],
            )
        })
        .unwrap()
    }

    pub fn state(&self, s: &Session<Picks>) -> NameStanding {
        s.pin().unwrap().view(self.datum).unwrap().state
    }

    pub fn unrelated(&self, s: &Session<Picks>) {
        edit(s, |d| d.set(self.model, Model::REVISION, 1)).unwrap();
    }
}
