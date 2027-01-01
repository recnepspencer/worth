#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::Answer;

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "ui.render", writes(Answer), effect = pure)]
pub struct RequestRender {}
