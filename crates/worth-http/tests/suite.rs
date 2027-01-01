#![forbid(unsafe_code)]

mod suite {
    mod async_routes;
    mod bank;
    mod client_contract;
    mod continuations;
    mod delivery;
    mod fences;
    mod fields;
    mod gate_subjects;
    mod governed;
    mod header_values;
    mod live_audiences;
    mod live_authority;
    mod live_sockets;
    mod live_wakes;
    mod mounts;
    mod post_quantum_tls;
    mod protocol_methods;
    mod protocol_routes;
    mod publication;
    mod refusal_twins;
    mod requests;
    mod schema_action_admission;
    mod session_standing;
    mod sessions;
    mod single_flight;
    mod transport;
    mod wal_reply;
    mod worker_handoff;

    /// Keep entity IDs fixed when comparing wire bytes across simulations of one Home.
    fn paired_key() -> bank::Test<worth_query_open::BirthKey> {
        worth_query_open::BirthKey::new([19; 32]).ok_or_else(|| "nonzero simulation key".into())
    }
}
