//! What a merge's workflow answers are called, for a program and for a reader.
use std::fmt;

use super::{WorkflowDivergence, WorkflowEvidenceCause, WorkflowHistoryChange, WorkflowMergeSide};

/// A stable code of each case, and what it says to a reader.
macro_rules! named {
    ($named:ty { $($case:ident: $code:literal, $says:literal;)+ }) => {
        impl $named {
            pub const fn code(self) -> &'static str {
                match self {
                    $(Self::$case => $code),+
                }
            }
        }

        impl fmt::Display for $named {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(match self {
                    $(Self::$case => $says),+
                })
            }
        }
    };
}

named!(WorkflowHistoryChange {
    Enrolled: "enrolled", "enrolled";
    Progressed: "progressed", "progressed";
    Ended: "ended", "ended";
    Withdrawn: "withdrawn", "withdrawn";
    Redefined: "redefined", "redefined";
});
named!(WorkflowMergeSide {
    Target: "target", "the target";
    Source: "source", "the source";
});
named!(WorkflowEvidenceCause {
    ReadChanged: "read_changed", "the other side changed what the evidence read";
    ReadFell: "read_fell", "what the evidence read had changed already where it was collected";
    ReadRemapped: "read_remapped", "the other side holds what the evidence read as another record";
    ApproverChanged: "approver_changed", "the other side changed the approver";
    GrantChanged: "grant_changed", "the other side changed the approver's grant";
    ApprovedRecordRemoved: "approved_record_removed", "the other side removed the approved record";
});
named!(WorkflowDivergence {
    BothProgressed: "both_progressed", "each side ran it";
    SubjectRemoved: "subject_removed", "the merged records do not hold its subject";
    SubjectRemapped: "subject_remapped", "the other side holds its subject as another record";
    PlaceTaken: "place_taken", "another live instance is about its subject";
});
