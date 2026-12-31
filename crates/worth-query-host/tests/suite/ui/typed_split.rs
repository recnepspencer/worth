use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthEntity};
use worth_query_host::{Draft, EntityName};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "lot.roles")]
#[repr(u16)]
pub enum Role { Part = 1 }

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "lot.side", role = Role)]
pub struct Side { pub n: u32 }

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "lot.wrong", role = Role)]
pub struct Wrong { pub n: u32 }

#[derive(WorthEntity)]
#[worth(name = "lot.parcel")]
pub struct Parcel { pub area: i64 }

#[derive(WorthEntity)]
#[worth(name = "lot.owner")]
pub struct Owner { pub number: i64 }

#[derive(WorthNamingScheme)]
#[worth(name = "lot.names", entity = Parcel, role = Role, split(Part = Side))]
pub struct Names;

#[derive(WorthNamingScheme)]
#[worth(name = "lot.unlisted", entity = Parcel, role = Role, split(Part = Side))]
pub struct Unlisted;

#[derive(WorthAction)]
#[worth(name = "lot.edit", writes(Parcel))]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(name = "lot.move", writes(Owner))]
pub struct Move {}

worth_program! {
    pub struct Lots;
    name: "lot.plan",   
    
    declare: [Parcel, Owner, Edit, Move, Names],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn wrong_write(w: &mut Draft<'_, Lots, Move>, name: EntityName) {
    let _ = w.split_entity::<Names, Side>(name, Role::Part, &[]);
}

fn wrong_inputs(w: &mut Draft<'_, Lots, Edit>, name: EntityName, row: EntityRef<Owner>) {
    let _ = w.split_entity::<Names, Wrong>(name, Role::Part, &[]);
    let _ = w.split_entity::<Unlisted, Side>(name, Role::Part, &[]);
    let _ = w.split_entity::<Names, Side>(name, Role::Part, &[(Side { n: 1 }, row)]);
}

fn main() {}
