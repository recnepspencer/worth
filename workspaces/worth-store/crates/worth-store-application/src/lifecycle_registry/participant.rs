// The variant list also defines the order, so the two cannot drift apart.
macro_rules! home_participants {
    ($($participant:ident),+ $(,)?) => {
        /// A subsystem whose custody follows the lifecycle of an application Home.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum HomeCustodyParticipant {
            $($participant),+
        }

        /// Dependency order for open, checkpoint, and fork. Shutdown reverses it.
        pub const ALL_PARTICIPANTS: [HomeCustodyParticipant; [$(stringify!($participant)),+].len()] = [
            $(HomeCustodyParticipant::$participant),+
        ];
    };
}

home_participants!(
    QueryJournal,
    Blobs,
    Relational,
    GlobalRelational,
    SignalOverlay,
    Checkpoint,
);
