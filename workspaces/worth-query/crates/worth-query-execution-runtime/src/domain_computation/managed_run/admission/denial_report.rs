use super::*;

impl std::fmt::Display for WorthQueryManagedRunAdmissionRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Managed run admission denied.")
    }
}

impl std::error::Error for WorthQueryManagedRunAdmissionRejection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
