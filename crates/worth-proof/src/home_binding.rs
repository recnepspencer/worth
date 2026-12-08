/// Move-only admission carrying an installed Home description and its native formats.
///
/// ```compile_fail,E0451
/// use worth_proof::AdmittedApplicationHomeBinding;
/// let _ = AdmittedApplicationHomeBinding { description: (), formats: () };
/// ```
#[derive(Debug)]
pub struct AdmittedApplicationHomeBinding<Description, Formats> {
    description: Description,
    formats: Formats,
}

impl<Description, Formats> AdmittedApplicationHomeBinding<Description, Formats> {
    /// Issued by Installation after checking the selected program, the complete
    /// roster, and the installed schema occurrence. The source fence limits issuance
    /// to that boundary.
    #[doc(hidden)]
    pub fn seal_installed_home_binding(description: Description, formats: Formats) -> Self {
        Self {
            description,
            formats,
        }
    }

    pub fn into_description(self) -> Description {
        self.description
    }

    pub fn into_native_parts(self) -> (Description, Formats) {
        (self.description, self.formats)
    }
}
