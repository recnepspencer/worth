//! The caller has no reinspection transition after a refused publication.
use super::super::performed::ReinspectionCredit;
use super::*;
pub struct QueuedMember<'frontier, Ready> {
    member: &'frontier mut RequiredMember<Ready>,
}
impl<Ready> RequiredFrontier<Ready> {
    pub fn queued_member(&mut self, index: usize) -> Option<QueuedMember<'_, Ready>> {
        let member = &mut self.members[index];
        (!member.caller).then_some(QueuedMember { member })
    }
}
impl<Ready> QueuedMember<'_, Ready> {
    pub fn refused(self, credit: Option<ReinspectionCredit>) -> bool {
        let Some(_credit) = credit else {
            self.member.state = MemberState::Pending;
            return false;
        };
        self.member.ready.clear_claim_binding();
        self.member.state = MemberState::Inspect;
        true
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Ready> RequiredFrontier<Ready> {
        #[doc(hidden)]
        pub fn queued_member_for_test(&mut self, index: usize) -> Option<QueuedMember<'_, Ready>> {
            Self::queued_member(self, index)
        }
    }

    impl<Ready> QueuedMember<'_, Ready> {
        #[doc(hidden)]
        pub fn refused_for_test(self, credit: Option<ReinspectionCredit>) -> bool {
            Self::refused(self, credit)
        }
    }
}
