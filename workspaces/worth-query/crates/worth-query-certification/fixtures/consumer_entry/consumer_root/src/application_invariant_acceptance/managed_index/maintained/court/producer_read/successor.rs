//! A source-owned producer derives again inside one edit: a later member that
//! changes what its aligned read saw reopens it as a successor round of the
//! same route. That round probes one retracted Native image. Its own generated
//! row is absent, and a later authored row remains visible in the same Source.
use super::later_append::{item, staged, Later};
use super::super::super::peer_scope::PRODUCER_TRIGGER;
use super::*;

/// As `staged`, in a world whose generated producer owns its route.
fn owned(
    probe: ProducerProbe,
    computation: bool,
    earlier: Option<Edit>,
    later: Edit,
    directory: &'static str,
    key: u64,
) -> Later {
    super::super::super::generated::producer::SOURCE_OWNED.set(true);
    let run = staged(probe, computation, earlier, later, directory, key);
    super::super::super::generated::producer::SOURCE_OWNED.set(false);
    run
}

/// A later stage that rewrites the note the producer's decision read: the
/// producer derives again without the stage touching any probed Source.
fn retrigger() -> Edit {
    Edit::Note {
        directory: "A".into(),
        note: "changed".into(),
    }
}

#[test]
fn a_reopened_round_probing_a_scope_its_chain_did_not_write_commits() {
    lifecycle::run(|| {
        PRODUCER_TRIGGER.set(Some("A"));
        // The peer is untouched by the envelope: both rounds take the
        // committed index, and the second round's read keeps its support.
        let aligned = owned(
            ProducerProbe::Peer("peer"),
            false,
            None,
            retrigger(),
            "peer",
            0x3104_0010,
        );
        // An earlier stage changed the peer: both rounds probe the applied
        // candidate, and the second round reads no record of its own chain.
        let applied = owned(
            ProducerProbe::Peer("peer"),
            false,
            Some(item("peer")),
            retrigger(),
            "peer",
            0x3104_0020,
        );
        PRODUCER_TRIGGER.set(None);
        // Two observations each: the producer really derived a second round.
        assert_eq!(
            aligned.observed,
            vec![Ok(vec!["p".to_owned()]), Ok(vec!["p".to_owned()])],
            "{}",
            aligned.detail
        );
        assert!(aligned.committed, "{}", aligned.detail);
        let both = vec!["late".to_owned(), "p".to_owned()];
        assert_eq!(applied.observed, vec![Ok(both.clone()), Ok(both)], "{}", applied.detail);
        assert!(applied.committed, "{}", applied.detail);
        assert_eq!(applied.rows, ["late", "p"]);
    });
}

#[test]
fn a_reopened_round_reads_its_managed_source_without_its_own_output() {
    lifecycle::run(|| {
        let run = owned(ProducerProbe::Own, false, None, item("catalog"), "catalog", 0x3104_0040);
        assert_eq!(
            run.observed,
            vec![
                Ok(vec!["c".to_owned()]),
                Ok(vec!["c".to_owned(), "late".to_owned()]),
            ],
            "{}",
            run.detail
        );
        assert!(run.committed, "{}", run.detail);
        assert_eq!(run.rows, ["c", "generated-item", "late"]);
    });
}

#[test]
fn an_aligned_peer_read_reopens_and_rederives_when_a_later_stage_edits_the_peer() {
    lifecycle::run(|| {
        let run = owned(ProducerProbe::Peer("peer"), false, None, item("peer"), "peer", 0x3104_0060);
        // Round one took the committed index for the unchanged peer. The
        // later stage's Item marked that read, qualified use reopened the
        // owned producer, and its second round read the peer on the applied
        // candidate, seeing the new Item: the stale decision is not used.
        assert_eq!(
            run.observed,
            vec![
                Ok(vec!["p".to_owned()]),
                Ok(vec!["late".to_owned(), "p".to_owned()]),
            ],
            "{}",
            run.detail
        );
        assert!(run.committed, "{}", run.detail);
        assert_eq!(run.rows, ["late", "p"]);
    });
}
