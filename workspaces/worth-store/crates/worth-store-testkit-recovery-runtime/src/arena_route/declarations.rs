pub use std::path::Path;

pub use {
    worth_store_physical_format::ExtentArenaId, worth_store_physical_format::ExtentArenaRange,
    worth_store_physical_format::PersistedRecordIdentity,
};

#[derive(Clone, Copy)]
pub struct RoutedExtent {
    pub record: PersistedRecordIdentity,
    pub range: ExtentArenaRange,
    pub generation: u64,
    pub extent: u64,
    pub payload_bytes: u64,
}

/// Literal C11 root-tree leaf walker for the crash oracle. It does not use
/// recovery's placement decoder or infer a file from an extent generation.
pub fn selected_routes(root: &Path) -> Vec<RoutedExtent> {
    let catalog = std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap();
    let generation = number(&catalog, 64);
    let manifest = std::fs::read(root.join(format!(
        "families/records/roots/root-{generation:016x}.manifest"
    )))
    .unwrap();
    assert!(manifest.len() >= 736);
    let anchor_count = usize::from(manifest[48 + 680]);
    assert!(anchor_count <= 32);
    assert_eq!(manifest.len(), 736 + anchor_count * 96);
    assert_eq!(manifest[88], 1);
    let mut pending = vec![manifest[96..168].to_vec()];
    let mut selected = Vec::new();
    while let Some(reference) = pending.pop() {
        let generation = number(&reference, 0);
        let block = number(&reference, 8);
        let bytes = std::fs::read(root.join(format!(
            "families/records/roots/root-{generation:016x}-block-{block:016x}.manifest"
        )))
        .unwrap();
        let stored_seal = u32::from_le_bytes(bytes[44..48].try_into().unwrap());
        assert_eq!(crc32c_parts(&[&bytes[..44], &bytes[48..]]), stored_seal);
        assert_eq!(
            stored_seal,
            u32::from_le_bytes(reference[20..24].try_into().unwrap())
        );
        assert_eq!(&bytes[10..12], &2_u16.to_le_bytes());
        let count = usize::from(u16::from_le_bytes(bytes[66..68].try_into().unwrap()));
        match bytes[68] {
            1 => {
                assert_eq!(bytes.len(), 88 + count * 88);
                for entry in bytes[88..].as_chunks::<88>().0.iter() {
                    if entry[24] != 2 {
                        continue;
                    }
                    let record = worth_store_physical_format::PersistedRecordIdentity::new(
                        entry[..16].try_into().unwrap(),
                        number(entry, 16),
                    )
                    .unwrap();
                    let range = worth_store_physical_format::ExtentArenaRange::new(
                        worth_store_physical_format::ExtentArenaId::new(number(entry, 32)).unwrap(),
                        number(entry, 56),
                        number(entry, 64),
                    )
                    .unwrap();
                    selected.push(RoutedExtent {
                        record,
                        range,
                        extent: number(entry, 40),
                        generation: number(entry, 48),
                        payload_bytes: number(entry, 72),
                    });
                }
            }
            2 => {
                assert_eq!(bytes.len(), 88 + count * 72);
                pending.extend(
                    bytes[88..]
                        .as_chunks::<72>()
                        .0
                        .iter()
                        .map(|chunk| chunk.to_vec()),
                );
            }
            _ => panic!("unknown C11 root-tree node kind"),
        }
    }
    selected
}

pub fn number(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

pub fn crc32c_parts(parts: &[&[u8]]) -> u32 {
    let mut crc = !0_u32;
    for bytes in parts {
        for byte in *bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
            }
        }
    }
    !crc
}

pub fn crc32c(bytes: &[u8]) -> u32 {
    crc32c_parts(&[bytes])
}
