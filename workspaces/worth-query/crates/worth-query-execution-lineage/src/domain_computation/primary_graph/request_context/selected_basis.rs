use super::SelectedQueryOrigin;

/// The read basis and provenance retained for one selected request.
pub struct SelectedRequestBasis<Basis> {
    origin: SelectedQueryOrigin,
    application_basis: Basis,
}

impl<Basis> SelectedRequestBasis<Basis> {
    pub fn new(application_basis: Basis) -> Self {
        Self {
            origin: SelectedQueryOrigin::default(),
            application_basis,
        }
    }

    pub fn set_origin(&mut self, origin: SelectedQueryOrigin) {
        self.origin = origin;
    }

    pub fn origin(&self) -> SelectedQueryOrigin {
        self.origin
    }

    pub fn application_basis(&self) -> &Basis {
        &self.application_basis
    }

    pub fn application_basis_mut(&mut self) -> &mut Basis {
        &mut self.application_basis
    }

    pub fn into_basis(self) -> Basis {
        self.application_basis
    }
}
