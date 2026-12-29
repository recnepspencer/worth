use super::lean_vector;

#[test]
fn audit_links_bind_optional_metadata_and_framed_original_bytes() {
    let model = include_str!("../../../../../proofs/lean/store/AuditSequence.lean");
    let bank = include_bytes!("../../../../worth-query-host/tests/suite/bank_world/audit.bin");
    let package =
        worth_store::AuditPackage::read(&mut bank.as_slice(), Default::default()).unwrap();
    let chain = package.into_chain().unwrap();
    let bytes = |name| {
        lean_vector(model, name)
            .into_iter()
            .map(|n| u8::try_from(n).unwrap())
            .collect::<Vec<_>>()
    };
    let mut digests = Vec::new();
    let offsets = lean_vector(model, "accountOffsets");
    assert_eq!(offsets.len(), 2);
    for ((lsn, n), start) in [29, 30]
        .into_iter()
        .zip(lean_vector(model, "lengthVector"))
        .zip(offsets)
    {
        let frame = chain
            .selected(chain.point(lsn).unwrap())
            .unwrap()
            .last()
            .unwrap();
        assert_eq!(frame.payload().len() as u64, n);
        let suffix = if lsn == 29 {
            vec![0; 6]
        } else {
            let suffix = bytes("suffixVector");
            let metadata = bytes("metaVector");
            assert_eq!(suffix.get(1..1 + metadata.len()), Some(metadata.as_slice()));
            suffix
        };
        // The optional account closes the commit operation. The ref
        // transaction then appends its publication writes and effects.
        let start = usize::try_from(start).unwrap();
        let end = start + suffix.len();
        assert_eq!(frame.payload().get(start..end), Some(suffix.as_slice()));
        let writes = if lsn == 29 { 2u32 } else { 0 };
        assert_eq!(
            frame.payload().get(end..end + 4),
            Some(writes.to_le_bytes().as_slice())
        );
        assert!(frame.payload().ends_with(&[0; 4]));
        digests.extend(chain.point(lsn).unwrap().prefix_digest());
    }
    assert_eq!(digests, bytes("digestVector"));
}
