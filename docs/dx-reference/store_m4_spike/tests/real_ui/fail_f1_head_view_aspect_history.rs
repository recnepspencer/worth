// Family 1: Head-only VisibilityProjectionView cannot invoke entity_aspect_history.
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::read::VisibilityProjectionView;

pub fn head_view_cannot_read_aspect_history(view: &VisibilityProjectionView, entity: EntityId) {
    let _ = view.entity_aspect_history(entity);
}

fn main() {}
