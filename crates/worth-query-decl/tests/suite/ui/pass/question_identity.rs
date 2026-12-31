use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "desk.book")]
struct Book { price: i64 }

#[derive(WorthBinaryValue, WorthQuestion)]
#[worth(name = "desk.selection", subject = selected)]
struct Selection { selected: EntityRef<Book> }

#[derive(WorthBinaryValue, WorthQuestion)]
#[worth(name = "desk.filter")]
struct Filter { selected: EntityRef<Book> }

fn authorize<A, B>() -> BranchAuthorization {
    BranchAuthorization::all_from(RebacPolicy::new())
}

worth_program! {
    struct Desk;
    name: "desk", 
    
    declare: [Book],
    authorization: authorize::<i64, bool>(),
}

fn main() {
    let selected = EntityRef::keyed(ScopeKey::named("desk"), b"book");
    assert_eq!(Selection { selected }.about(), Some(selected.id()));
    assert_eq!(Filter { selected }.about(), None);
}
