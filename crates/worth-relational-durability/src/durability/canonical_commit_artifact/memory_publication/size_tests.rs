use super::*;

#[test]
fn memory_frame_refuses_unrepresentable_lengths_before_allocation() {
    assert_eq!(frame_len(usize::MAX - HEADER_LEN).unwrap(), usize::MAX);
    assert!(matches!(
        frame_len(usize::MAX - HEADER_LEN + 1),
        Err(Denial::FrameSizeOverflow)
    ));
}
