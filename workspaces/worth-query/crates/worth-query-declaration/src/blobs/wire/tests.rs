use super::{AspectValue, BlobFieldBinding, InlineBytes};
use crate::application_schema::{
    ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
};

#[test]
fn canonical_blob_metadata_has_a_fixed_versioned_shape() {
    let mut bytes = vec![1];
    bytes.extend([0x29; 32]);
    bytes.extend([0x71; 32]);
    bytes.extend([0x20, 0, 0, 0x04, 0, 0, 0, 0]);
    let wire = AspectValue::InlineBytes(InlineBytes::try_new(bytes.clone()).unwrap());
    let field = BlobFieldBinding::decode(&wire).unwrap();
    assert_eq!(field.byte_len(), (64 << 20) + 32);
    assert_eq!(field.digest(), [0x71; 32]);
    assert_eq!(BlobFieldBinding::stored_object(&field), &[0x29; 32]);
    assert_eq!(BlobFieldBinding::encode(&field).unwrap(), wire);

    bytes[0] = 2;
    let unsupported = AspectValue::InlineBytes(InlineBytes::try_new(bytes).unwrap());
    assert!(BlobFieldBinding::decode(&unsupported).is_err());
}
