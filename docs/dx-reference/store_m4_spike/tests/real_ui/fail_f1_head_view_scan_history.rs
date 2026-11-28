// Family 1: Head-only VisibilityProjectionView cannot invoke scan_history.
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::read::VisibilityProjectionView;

pub fn head_view_cannot_scan_history(view: &VisibilityProjectionView, entity: EntityId) {
    let _ = view.scan_history(entity);
}

fn main() {}
