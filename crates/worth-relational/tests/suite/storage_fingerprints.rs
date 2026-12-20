//! The commit-log record keeps its known-answer type fingerprint. The
//! fingerprint folds the record's field list and every nested record's
//! fingerprint, so any change to the fold or to a field moves this tag and
//! every logged commit would stop decoding.

use worth_relational::RootDelta;
use worth_value::WorthBinaryValue;

#[test]
fn logged_root_deltas_keep_their_known_answer_wire_tag() {
    assert_eq!(RootDelta::FINGERPRINT.wire_tag(), 0xfbe6_ad1b_754f_20a7);
}
