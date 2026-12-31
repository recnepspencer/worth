use worth_query_decl::{Label, WorthEntity, WorthIndex};

#[derive(WorthEntity)]
#[worth(name = "acme.note")]
pub struct Note {
    pub title: Label<64>,
}

#[derive(WorthIndex)]
#[worth(name = "acme.note_by_title", on = Note, ordered(title))]
pub struct NoteByTitle;

fn main() {}
