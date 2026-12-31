use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity, WorthKey,
    WorthProducer,
};

#[derive(WorthEntity)]
#[worth(name = "address.book")]
pub struct Book {
    pub edition: u64,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "address.number", version = 1)]
pub struct Number(pub EntityRef<Book>, pub u64);

#[derive(WorthEntity)]
#[worth(name="address.page",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Page {
    pub book: EntityRef<Book>,
    #[worth(link=Next)]
    pub next: EntityRef<Page>,
}

#[derive(WorthEntity)]
#[worth(name="address.note",disclosed_with=Book,via=book,local_key=Number)]
pub struct Note {
    pub book: EntityRef<Book>,
    pub number: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="address.next",from=Page,to=Page,max_out=1,on_delete=block)]
pub struct Next;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="address.related",from=Page,to=Page)]
pub struct Related;

#[derive(WorthProducer)]
#[worth(name="address.publish", subject = Book, output=u64, emits(Page,Note,Related))]
pub struct Publish;

#[derive(WorthAction)]
#[worth(name = "address.edit", writes(Next, Related))]
pub struct Edit {}

worth_program! {
    pub struct Books;
    name:"address.books",
    entities:[Book,Page,Note],
    relations:[Next,Related],
    actions:[Edit],
    producers:[Publish],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
