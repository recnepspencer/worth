use super::*;

impl<Lane: ReadmissionLane + 'static> std::fmt::Display for ConvergenceReadmissionDenied<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Convergence readmission denied.")
    }
}

impl<Lane: ReadmissionLane + 'static> std::fmt::Debug for ConvergenceReadmissionDenied<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConvergenceReadmissionDenied")
            .finish_non_exhaustive()
    }
}

impl<Lane: ReadmissionLane + 'static> std::error::Error for ConvergenceReadmissionDenied<Lane> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.association.managed)
    }
}
