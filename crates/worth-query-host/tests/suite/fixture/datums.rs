//! The release branch requires every datum to resolve. Work branches
//! deliberately allow broken picks.
use super::{config, principal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, BranchGateDecl, BranchPolicyDecl, EntityRef, Landing,
    NameStanding, NamedRef, RebacPolicy, Scope, ScopeRows, Violation, WorthAction, WorthBranch,
    WorthBranchPolicy, WorthGate, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
    WorthSchema,
};
use worth_query_host::{
    Acted, BranchId, Draft, EntityName, Error, Home, RamDisk, RamMedia, Run, Session,
};

#[derive(WorthSchema)]
#[worth(entity = "pick.model")]
pub struct Model {
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "pick.face", disclosed_with = Model)]
pub struct Face {
    pub model: EntityRef<Model>,
    pub area: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "pick.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "pick.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "pick.faces", entity = Face, role = Role, split(Side = Side))]
pub struct Faces;

#[derive(WorthNamingScheme)]
#[worth(scheme = "pick.edges", entity = Face, role = Role, split(Side = Side))]
pub struct Edges;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum", disclosed_with = Model)]
pub struct Datum {
    pub model: EntityRef<Model>,
    #[worth(named(standing = state))]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(WorthAction)]
#[worth(action = "pick.edit", writes(Model, Face, Datum))]
pub struct Edit {}

pub struct Resolve;
impl WorthGate for Resolve {
    const NAME: &'static str = "pick.resolve";
    const REASONS: &'static [&'static str] = &["choose", "repair"];
    type Entity = Datum;

    fn prepare_scope(_: &Landing) -> Scope<Datum> {
        Scope::table()
    }

    fn check(_: &Landing, _: &Scope<Datum>, rows: ScopeRows<'_, Datum>) -> Result<(), Violation> {
        for row in rows.iter().filter(|row| row.exists()) {
            let reason = match row.get(Datum::STATE)? {
                NameStanding::Live => continue,
                NameStanding::Choose => "choose",
                NameStanding::Retired | NameStanding::Unresolved => "repair",
            };
            return Err(Violation::with_subject(reason, row.id()));
        }
        Ok(())
    }
}

pub struct Release;
impl WorthBranchPolicy for Release {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("pick.release", &[BranchGateDecl::of::<Resolve>()], &[]);
}

#[derive(WorthBranch)]
#[worth(branch = "main", policy = Release)]
pub struct Main;

worth_program! {
    pub struct Picks;
    name: "pick", entities: [Model, Face, Datum], actions: [Edit],
    naming: [Faces, Edges], branches: [Main], policies: [Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn open(disk: &RamDisk) -> Home<Picks> {
    Home::open(RamMedia::new(disk), config()).unwrap().0
}

pub fn edit<T>(
    s: &Session<Picks>,
    f: impl FnMut(&mut Draft<'_, Picks, Edit>) -> Result<T, Error>,
) -> Result<T, Error> {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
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
        let datum = d.insert(
            NewDatum {
                model,
                target: NamedRef::new(parent.id()),
            }
            .build()?,
        )?;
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
