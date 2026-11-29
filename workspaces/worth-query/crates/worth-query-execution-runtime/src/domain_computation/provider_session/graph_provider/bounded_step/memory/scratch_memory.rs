use crate::domain_computation::WorthQueryGraphProviderStepDenial;

pub fn allocate_scratch_bytes(
    byte_count: usize,
) -> Result<Vec<u8>, WorthQueryGraphProviderStepDenial> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(byte_count).map_err(|cause| {
        WorthQueryGraphProviderStepDenial::allocation_failed(
            "provider scratch-memory allocation failed",
            cause,
        )
    })?;
    bytes.resize(byte_count, 0);
    Ok(bytes)
}
