use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, FieldRef, RebacPolicy, WorthBinaryValue,
    WorthProducer, WorthSchema,
};
use worth_query_host::{Emit, RowSet, Slot, Unproduced};

#[derive(WorthSchema)]
#[worth(entity = "ui.frame")]
pub struct Frame {
    pub number: u64,
    pub image: Option<BlobField<Picture>>,
}

#[derive(WorthSchema)]
#[worth(entity = "ui.scene")]
pub struct Scene {
    pub frames: u64,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "ui.picture")]
pub struct Picture {
    pub width: u32,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "ui.sound")]
pub struct Sound {
    pub hertz: u32,
}

#[derive(WorthProducer)]
#[worth(producer = "ui.render", evaluation = fresh, output = u64, reads(Scene), emits(Frame))]
pub struct Render;

worth_program! {
    pub struct Studio;
    name: "ui.studio",
    entities: [Scene, Frame],
    producers: [Render],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The lawful twin: a picture attaches to the picture field.
fn attach(rows: &mut RowSet<Render>, slot: &Slot<Frame>) -> Result<(), Unproduced> {
    rows.attach_blob(slot, Frame::IMAGE, &Picture { width: 4 })
}

fn main() {
    let _ = attach;
    let _: Option<FieldRef<Frame, u64>> = None;
}
