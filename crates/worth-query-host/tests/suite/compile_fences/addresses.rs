use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthKey,
    WorthProducer, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "address.book")]
pub struct Book {
    pub edition: u64,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(key = "address.number", version = 1)]
pub struct Number(pub EntityRef<Book>, pub u64);

#[derive(WorthSchema)]
#[worth(entity="address.page",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Page {
    pub book: EntityRef<Book>,
    #[worth(link=Next)]
    pub next: EntityRef<Page>,
}

#[derive(WorthSchema)]
#[worth(entity="address.note",disclosed_with=Book,via=book,local_key=Number)]
pub struct Note {
    pub book: EntityRef<Book>,
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(relation="address.next",from=Page,to=Page,max_out=1,on_delete=block)]
pub struct Next;

#[derive(WorthSchema)]
#[worth(relation="address.related",from=Page,to=Page)]
pub struct Related;

#[derive(WorthProducer)]
#[worth(producer="address.publish", evaluation=fresh,output=u64,reads(Book),required,emits(Page,Note,Related))]
pub struct Publish;

#[derive(WorthAction)]
#[worth(action = "address.edit", writes(Next, Related))]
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
