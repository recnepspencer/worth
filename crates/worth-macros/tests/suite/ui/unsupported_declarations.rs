#[derive(worth_macros::WorthAction)]
#[worth(name = "bank.pay", writes(Account), bypassable_by = Override)]
pub struct Pay;

#[derive(worth_macros::WorthRelation)]
#[worth(name = "bank.next", from = Account, to = Account, orbit)]
pub struct Next;

#[derive(worth_macros::WorthRelation)]
#[worth(name = "bank.link", from = Account, to = Account, valid_from = start)]
pub struct Window;

#[derive(worth_macros::WorthRelation)]
#[worth(name = "bank.until", from = Account, to = Account, expires_at = end)]
pub struct Until;

#[derive(worth_macros::WorthNamingScheme)]
#[worth(name = "bank.names", entity = Account, role = Role, on_split = keep_parent)]
pub struct Names;

fn main() {}
