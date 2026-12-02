//! A World checkpoint image carries each journaled step, and reopen from that
//! image and the rows after it installs the same heads.
use super::*;

fn checkpoint(f: &Fixture, request: &ExecutionRequest<'_, '_>) -> Vec<u8> {
    let prepared = f
        .world
        .checkpoint_port()
        .unwrap()
        .prepare_home_checkpoint(request)
        .unwrap();
    prepared
        .validate_previous_selected(prepared.bytes(), request)
        .unwrap();
    prepared.bytes().to_vec()
}

fn selected(
    request: &ExecutionRequest<'_, '_>,
    input: &[u8],
) -> worth_execution::ExecutionImmutableBytes {
    let mut bytes =
        worth_execution::ExecutionRequestArrayBuilder::allocate(*request, input.len()).unwrap();
    bytes.extend_from_slice(input).unwrap();
    bytes.seal_immutable_bytes().unwrap()
}

#[test]
fn steps_before_and_after_a_world_checkpoint_reopen_from_its_image() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let undone = step_to(&f, &request, &head(&f), commits[1]).unwrap();
    let image = checkpoint(&f, &request);
    // A step and a write after the image are journal rows it does not cover.
    let redone = step_to(&f, &request, &undone, commits[2]).unwrap();
    let written = publish(&f, &request, redone, "after-image");
    assert_eq!(parent(&written), Some(commits[2]));
    let expected = at(&written);
    drop((undone, written));

    let f = f
        .try_reopen_selected(&request, Some(selected(&request, &image)))
        .unwrap();
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    assert_eq!(parent(&reopened), Some(commits[2]));
    owners_agree(&f, &reopened);
    drop(reopened);
    let image = selected(&request, &checkpoint(&f, &request));
    let f = f.try_reopen_selected(&request, Some(image)).unwrap();
    owners_agree(&f, &head(&f));
    f.finish(&request);
}
