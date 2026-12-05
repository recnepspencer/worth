use super::sealed_payload_is_sparse;
use super::{Admission, ResumeOrder, SealedGeneration};

fn generation(segment: u64, generation: u64) -> SealedGeneration {
    SealedGeneration {
        segment,
        generation,
    }
}

/// Replays one pass over `candidates` (ascending, as membership yields
/// them), wrapping at the end once.
fn pass(after: Option<SealedGeneration>, candidates: &[SealedGeneration]) -> Vec<SealedGeneration> {
    let mut order = ResumeOrder::after(after);
    let mut visited = Vec::new();
    loop {
        for candidate in candidates {
            match order.admit(*candidate) {
                Admission::Skip => {}
                Admission::Consider => visited.push(*candidate),
                Admission::Done => return visited,
            }
        }
        if !order.wrap() {
            return visited;
        }
    }
}

#[test]
fn sparse_generations_are_eligible_at_every_page_boundary() {
    for file_bytes in (16 * 1024..=512 * 1024).step_by(16 * 1024) {
        let half = file_bytes / 2;
        assert!(sealed_payload_is_sparse(0, file_bytes));
        assert!(sealed_payload_is_sparse(half, file_bytes), "{file_bytes}");
        assert!(
            !sealed_payload_is_sparse(half + 1, file_bytes),
            "{file_bytes}"
        );
    }
}

#[test]
fn a_pass_resumes_after_the_cursor_and_visits_every_candidate_once() {
    let all = [
        generation(1, 1),
        generation(1, 3),
        generation(2, 2),
        generation(4, 1),
    ];
    assert_eq!(pass(None, &all), all.to_vec());
    assert_eq!(
        pass(Some(generation(1, 3)), &all),
        vec![
            generation(2, 2),
            generation(4, 1),
            generation(1, 1),
            generation(1, 3)
        ]
    );
    // A cursor whose generation has since left membership still resumes.
    assert_eq!(
        pass(Some(generation(3, 9)), &all),
        vec![
            generation(4, 1),
            generation(1, 1),
            generation(1, 3),
            generation(2, 2)
        ]
    );
}
