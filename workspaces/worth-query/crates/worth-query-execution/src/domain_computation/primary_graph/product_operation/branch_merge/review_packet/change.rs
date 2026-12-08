//! Canonical encoding of the reviewed semantic delta.
use super::super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::Canonical;
use crate::domain_computation::primary_graph::workflow::merge::WorkflowHistoryChange;

impl Canonical<'_> {
    pub(in super::super) fn change(&mut self, change: &WorthQuerySemanticChange) {
        let imported = self.1;
        match change {
            WorthQuerySemanticChange::Entity {
                entity,
                change,
                values,
            } => {
                self.tag(0);
                self.entity(entity);
                self.tag(record_change(*change));
                // A record's fields by their columns, whatever order it held them in.
                let ordinary = (values.iter()).map(|(column, value)| {
                    let mut field = Canonical(Vec::new(), imported);
                    field.column(column);
                    field.value(Some(value));
                    field.0
                });
                let secrets = values.secrets().iter().map(|(column, summary)| {
                    let mut field = Canonical(Vec::new(), imported);
                    field.column(column);
                    field.secret(summary.as_ref());
                    field.0
                });
                let mut fields: Vec<Vec<u8>> = ordinary.chain(secrets).collect();
                fields.sort_unstable();
                self.count(fields.len());
                fields.iter().for_each(|field| self.bytes(field));
            }
            WorthQuerySemanticChange::Field {
                entity,
                column,
                before,
                after,
                ..
            } => {
                self.tag(1);
                self.entity(entity);
                self.column(column);
                self.value(before.as_ref());
                self.value(after.as_ref());
            }
            WorthQuerySemanticChange::SecretField {
                entity,
                column,
                before,
                after,
                ..
            } => {
                self.tag(6);
                self.entity(entity);
                self.column(column);
                self.secret(before.as_ref());
                self.secret(after.as_ref());
            }
            WorthQuerySemanticChange::Relation {
                relation,
                from,
                to,
                change,
                ..
            } => {
                self.tag(2);
                self.bytes(relation.as_bytes());
                self.entity(from);
                self.entity(to);
                self.tag(record_change(*change));
            }
            WorthQuerySemanticChange::RelationField {
                relation,
                kind,
                from,
                to,
                column,
                before,
                after,
                ..
            } => {
                self.tag(5);
                self.tag(u8::from(relation.is_some()));
                if let Some(id) = relation {
                    self.u64(u64::from(id.partition_id.0));
                    self.u64(id.local_slot_value());
                    self.u64(u64::from(id.generation_value()));
                }
                self.bytes(kind.as_bytes());
                self.entity(from);
                self.entity(to);
                self.column(column);
                self.value(before.as_ref());
                self.value(after.as_ref());
            }
            WorthQuerySemanticChange::Naming { name, change } => {
                use super::super::change::WorthQueryNamingChange as Naming;
                self.tag(4);
                self.name_key(*name);
                self.tag(match change {
                    Naming::Bound => 0,
                    Naming::Ended => 1,
                    Naming::Rebound => 2,
                    Naming::SplitInto { .. } => 3,
                    Naming::MergedInto { .. } => 4,
                    Naming::GroupRepartitioned => 5,
                });
                match change {
                    Naming::SplitInto { successors } => {
                        self.count(successors.len());
                        successors.iter().for_each(|name| self.name_key(*name));
                    }
                    Naming::MergedInto { successor } => self.name_key(*successor),
                    _ => {}
                }
            }
            WorthQuerySemanticChange::Workflow {
                workflow,
                subject,
                change,
            } => {
                self.tag(3);
                self.bytes(workflow.as_bytes());
                self.tag(u8::from(subject.is_some()));
                if let Some(subject) = subject {
                    self.entity(subject);
                }
                self.tag(workflow_change(*change));
            }
        }
    }
}
const fn record_change(change: WorthQueryRecordChange) -> u8 {
    match change {
        WorthQueryRecordChange::Added => 0,
        WorthQueryRecordChange::Removed => 1,
        WorthQueryRecordChange::Moved => 2,
    }
}

const fn workflow_change(change: WorkflowHistoryChange) -> u8 {
    match change {
        WorkflowHistoryChange::Enrolled => 0,
        WorkflowHistoryChange::Progressed => 1,
        WorkflowHistoryChange::Ended => 2,
        WorkflowHistoryChange::Withdrawn => 3,
        WorkflowHistoryChange::Redefined => 4,
    }
}
