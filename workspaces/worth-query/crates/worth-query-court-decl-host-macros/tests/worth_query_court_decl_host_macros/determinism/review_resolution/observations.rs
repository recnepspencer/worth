//! ITF projection of the results returned by the installed Home.
use std::path::Path;

use serde::Serialize;
use serde_json::json;
use worth_foundational::Sha256Digest;
use worth_query_host::facade::branches::{
    MergeDenial, PreviewOutcome, ProductRevision, ReviewPacket,
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial as QueryDenial,
    primary_graph::{
        WorthQueryEntityResolutionDenialKind as EntityDenial, WorthQueryEntityResolutionRefusalKind,
    },
};

use super::*;

#[derive(Serialize)]
pub(super) struct Graph {
    pub value: u8,
    pub live: Vec<u8>,
    pub edges: Vec<[u8; 2]>,
    pub owned: Vec<[u8; 2]>,
}

impl Graph {
    pub(super) fn read(room: &Stockroom, titles: &[String; 2]) -> Self {
        let main = room.main();
        let agent = room.session();
        let vertex = |sku: &str| match sku {
            "bolt" => 0,
            "nut" => 1,
            "washer" => 2,
            other => panic!("unexpected dependency endpoint {other}"),
        };
        let items = ["bolt", "nut", "washer"].map(|sku| room.item(main, sku));
        let value = titles
            .iter()
            .position(|title| *title == items[0].as_ref().unwrap().title)
            .unwrap() as u8;
        let mut live = items
            .iter()
            .enumerate()
            .filter_map(|(id, row)| row.as_ref().map(|_| id as u8))
            .collect::<Vec<_>>();
        let mut edges = Vec::new();
        for sku in ["bolt", "nut"] {
            let rows = agent.query(ReadDependencies { sku: sku.into() }).unwrap();
            edges.extend(rows.iter().map(|row| [vertex(sku), vertex(&row.sku)]));
        }
        edges.sort_unstable();
        let mut owned = Vec::new();
        match agent.query(ReadComponent {
            component_key: "wing".into(),
        }) {
            Ok(rows) => {
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].title, titles[1]);
                live.push(3);
                let owners = agent
                    .query(ReadComponentOwner {
                        component_key: "wing".into(),
                    })
                    .unwrap();
                owned.extend(owners.iter().map(|row| [3, vertex(&row.sku)]));
            }
            Err(QueryDenial::ScopeResolution(cause))
                if cause.kind()
                    == EntityDenial::Refused(
                        WorthQueryEntityResolutionRefusalKind::UnknownEntity,
                    ) => {}
            Err(cause) => panic!("component query didn't resolve: {cause:?}"),
        }
        Self {
            value,
            live,
            edges,
            owned,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Row {
    pub took: &'static str,
    pub reply: &'static str,
    pub actor: u8,
    pub kind: u8,
    pub choice: u8,
    pub revision: u64,
    pub head_moved: bool,
    pub digest_matches: bool,
    pub images: Vec<Graph>,
    pub packet_choices: Vec<Vec<u8>>,
    pub packet_version: u16,
    pub scoped: Vec<[u8; 32]>,
}

impl Row {
    pub(super) fn new(took: &'static str, reply: &'static str) -> Self {
        Self {
            took,
            reply,
            actor: 0,
            kind: 0,
            choice: 0,
            revision: 0,
            head_moved: false,
            digest_matches: false,
            images: Vec::new(),
            packet_choices: Vec::new(),
            packet_version: 0,
            scoped: Vec::new(),
        }
    }

    pub(super) fn at_target(mut self, room: &Stockroom, at: ProductRevision) -> Self {
        self.head_moved = head(room, room.main()) != at;
        self
    }

    pub(super) fn seal_refusal(
        room: &Stockroom,
        at: ProductRevision,
        denial: BranchDenial,
    ) -> Self {
        let reply = match denial {
            BranchDenial::ConflictsRemain => "ConflictsRemain",
            BranchDenial::AcyclicityViolation => "AcyclicityViolation",
            BranchDenial::Merge(MergeDenial::OwnedParentMissing) => "OwnedParentMissing",
            other => panic!("unexpected seal refusal: {other:?}"),
        };
        let row = Self::new("Seal", reply).at_target(room, at);
        assert!(!row.head_moved, "{reply} moved the target");
        row
    }

    pub(super) fn packet(room: &Stockroom, at: ProductRevision, packet: &ReviewPacket) -> Self {
        let moved = head(room, room.main()) != at;
        assert!(!moved);
        assert_eq!(packet.schema_version(), 3);
        assert_eq!(packet.resolved_conflicts().len(), 3);
        let mut choices = packet
            .resolved_conflicts()
            .iter()
            .map(|(_, recorded)| recorded.bytes().to_vec())
            .collect::<Vec<_>>();
        choices.sort_unstable();
        Self {
            head_moved: moved,
            packet_choices: choices,
            packet_version: packet.schema_version(),
            ..Self::new("Submit", "Proposed")
        }
    }

    pub(super) fn approval(actor: u8, digest_matches: bool, reply: &'static str) -> Self {
        Self {
            actor,
            digest_matches,
            ..Self::new("Approve", reply)
        }
    }
}

pub(super) fn scoped_preview(room: &Stockroom) -> Row {
    let target = room.cut(room.main(), "disclosed-target");
    let peers = ["source", "peer"];
    let [visible, hidden] =
        peers.map(
            |peer| match room.preview(target, room.branch(peer)).unwrap() {
                PreviewOutcome::Preview(preview) => preview,
                other => panic!("whole preview: {other:?}"),
            },
        );
    assert!(
        visible.changes().len() < hidden.changes().len(),
        "the whole product sees the extra component"
    );
    let scoped = peers.map(|peer| {
        let PreviewOutcome::Preview(preview) =
            disclosure_court::preview(room, "disclosed-target", peer)
        else {
            panic!("counsel sees the title disagreement");
        };
        assert!(preview.scope_filtered());
        assert_eq!(preview.conflicts().len(), 1);
        serde_json::to_vec(&(preview.changes(), preview.conflicts())).unwrap()
    });
    assert_eq!(scoped[0], scoped[1]);
    Row {
        scoped: scoped
            .iter()
            .map(|bytes| {
                let mut digest = Sha256Digest::default();
                digest.update(bytes);
                digest.finish()
            })
            .collect(),
        ..Row::new("Disclose", "Preview")
    }
}

#[derive(Default)]
pub(super) struct Trace(Vec<Row>);

impl Trace {
    pub(super) fn new(initial: Graph, head_moved: bool) -> Self {
        Self(vec![
            Row::new("Open", "Conflicted"),
            Row {
                head_moved,
                images: vec![initial],
                ..Row::new("ReadTarget", "Observed")
            },
        ])
    }

    pub(super) fn push(&mut self, row: Row) {
        self.0.push(row);
    }

    pub(super) fn write(&self, dir: &Path, medium: &str, seed: u64) {
        let vars = serde_json::to_value(&self.0[0]).unwrap();
        let vars = vars.as_object().unwrap().keys().collect::<Vec<_>>();
        let itf = json!({
            "#meta": { "format": "ITF", "source": "worth-query MergeSession" },
            "vars": vars,
            "states": self.0,
        });
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join(format!("merge-session-{medium}-{seed}.itf.json")),
            serde_json::to_vec(&itf).unwrap(),
        )
        .unwrap();
    }
}
