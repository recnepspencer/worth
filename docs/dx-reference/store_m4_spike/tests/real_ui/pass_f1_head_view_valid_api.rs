// Positive control (Family 1): real public Head view & identity types compile cleanly.
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::read::VisibilityProjectionView;

pub fn head_view_accepts_lawful_head_lookup(
    view: &VisibilityProjectionView,
    _entity: EntityId,
) -> bool {
    view.is_exact_basis()
}

fn main() {}
