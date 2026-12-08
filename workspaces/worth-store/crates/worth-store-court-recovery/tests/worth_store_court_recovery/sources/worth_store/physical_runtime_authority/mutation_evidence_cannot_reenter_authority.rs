use worth_store::physical_runtime::PhysicalMutationPerformanceEvidence;

fn performance_evidence_cannot_acknowledge(evidence: PhysicalMutationPerformanceEvidence) {
    let _ = evidence.into_acknowledgment();
}

fn main() {}
