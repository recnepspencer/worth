//! Request custody for a selection whose basis has been prepared for sharing.

pub struct SharedSelectedProductOperation<Selection> {
    selected: Selection,
}

impl<Selection> SharedSelectedProductOperation<Selection> {
    pub(super) fn from_prepared_basis(selected: Selection) -> Self {
        Self { selected }
    }

    pub fn selected(&self) -> &Selection {
        &self.selected
    }
}
