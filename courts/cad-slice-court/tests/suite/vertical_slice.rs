//! The 200-body vertical slice runs its whole lifecycle on a RAM home and
//! on a directory home, and every reader observes exactly the same
//! bodies, fields, spatial answers and mesh digests on both after the
//! cold reboot.

use cad_slice_court::Observed;
use worth_query_host::DisclosedField;

use super::lifecycle::{run, Transcript};
use crate::Medium;

/// How many bodies a survey shows, and how many show a sensitive field.
fn shown(survey: &[Observed]) -> (usize, usize) {
    let visible = survey.iter().flatten().count();
    let sensitive = (survey.iter().flatten())
        .filter(|(_, fields)| matches!(fields[2], Some(DisclosedField::Value(_))))
        .count();
    (visible, sensitive)
}

fn report(medium: &str, transcript: &Transcript) {
    println!(
        "cad-slice {medium}: designer sees {:?}, reviewer {:?}, frontier pin {:?}, \
         reviewer snapshot pinned before revocation {:?} (bodies, sensitive fields shown)",
        shown(&transcript.designer),
        shown(&transcript.reviewer),
        shown(&transcript.frontier),
        shown(&transcript.pinned_before_revocation),
    );
}

#[test]
fn the_slice_lifecycle_is_identical_on_ram_and_directory_homes() {
    let ram = run(&Medium::ram());
    let dir = run(&Medium::dir("vertical-slice"));
    report("ram", &ram);
    report("dir", &dir);
    assert_eq!(
        shown(&ram.designer),
        (200, 200),
        "the designer sees every body in full"
    );
    assert_eq!(
        shown(&ram.reviewer),
        (180, 0),
        "revoked: shared rows only, no sensitive field"
    );
    assert_eq!(
        shown(&ram.frontier),
        (180, 0),
        "the revocation holds on the durable pin"
    );
    assert_eq!(ram, dir, "RAM and directory homes disclose identically");
}
