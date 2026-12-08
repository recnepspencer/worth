pub(crate) use std::path::PathBuf;

pub(crate) use crate::format_vectors::support::temporary_root::TemporaryRoot;

pub(crate) const NAMESPACE_IDENTITY_HEX: &str = concat!(
    "5753544e53494400020001006c00000002000000010010000102030405060708",
    "090a0b0c0d0e0f10020020000101010101010101010101010101010101010101",
    "010101010101010101010101b19f5739f6b2a2be21cea999b7ad46b9bfe02f49",
    "b5979e849f01189865ecddcf",
);

pub(crate) const CURRENT_SELECTOR_HEX: &str = concat!(
    "57525354303030310b0202000040000001010118300000003b0000000b000000",
    "000000000000000000000000417088090102030405060708090a0b0c0d0e0f10",
    "0101000000000000000000000000000000000000000000000002000040000001",
    "0101180000000000000000"
);
pub(crate) const PREVIOUS_SELECTOR_HEX: &str = concat!(
    "57525354303030310b0202000040000001010118300000003b0000000c000000",
    "000000000000000000000000368e18fc0102030405060708090a0b0c0d0e0f10",
    "0201000000000000000000000000000000000000000000000002000040000001",
    "0101180000000000000000"
);
pub(crate) const ROOT_MANIFEST_HEX: &str = concat!(
    "575253543030303102020200004000000101011830000000b002000001000000",
    "000000000000000000000000e595995601000000000000000700000000000000",
    "0200000000000000000000000000000001000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000443322110000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000001000000000000000100000000000000",
    "0100000000000000010000000000000000000000887766550100000000000000",
    "0100000000000000000000000000000001000000000000000100000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000010000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000000"
);

pub(crate) struct StoreFixture {
    pub(crate) _temporary: TemporaryRoot,
    pub(crate) store: PathBuf,
    pub(crate) records: PathBuf,
    pub(crate) roots: PathBuf,
    pub(crate) report: PathBuf,
}

pub(crate) fn clean_store(label: &str) -> StoreFixture {
    let temporary = crate::format_vectors::support::temporary_root::TemporaryRoot::new(label);
    let store = temporary.path().join("store");
    let records = store.join("families/records");
    let roots = records.join("roots");
    let namespace = store.join("namespace");
    let reports = temporary.path().join("reports");
    std::fs::create_dir_all(&roots).unwrap();
    std::fs::create_dir(&namespace).unwrap();
    std::fs::create_dir(&reports).unwrap();
    std::fs::write(namespace.join("identity"), namespace_identity_bytes()).unwrap();
    std::fs::write(
        records.join("root-current.selector"),
        current_selector_bytes(),
    )
    .unwrap();
    std::fs::write(
        records.join("root-previous.selector"),
        previous_selector_bytes(),
    )
    .unwrap();
    std::fs::write(
        roots.join("root-0000000000000001.manifest"),
        root_manifest_bytes(),
    )
    .unwrap();
    StoreFixture {
        _temporary: temporary,
        store,
        records,
        roots,
        report: reports.join("observation.json"),
    }
}

pub(crate) fn namespace_identity_bytes() -> Vec<u8> {
    decode_hex(NAMESPACE_IDENTITY_HEX)
}

pub(crate) fn current_selector_bytes() -> Vec<u8> {
    decode_hex(CURRENT_SELECTOR_HEX)
}
pub(crate) fn previous_selector_bytes() -> Vec<u8> {
    decode_hex(PREVIOUS_SELECTOR_HEX)
}
pub(crate) fn root_manifest_bytes() -> Vec<u8> {
    decode_hex(ROOT_MANIFEST_HEX)
}

pub(crate) fn decode_hex(value: &str) -> Vec<u8> {
    assert_eq!(value.len() % 2, 0);
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (hex_digit(pair[0]) << 4) | hex_digit(pair[1]))
        .collect()
}

pub(crate) fn hex_digit(value: u8) -> u8 {
    match value {
        b'0'..=b'9' => value - b'0',
        b'a'..=b'f' => value - b'a' + 10,
        _ => panic!("literal fixture contains non-hex byte"),
    }
}
