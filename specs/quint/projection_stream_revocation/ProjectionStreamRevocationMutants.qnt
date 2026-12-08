module EveryCommitSpendsPeerSequence {
  import ProjectionStreamRevocation(MUTANT = "every commit", COALESCE = false).* from "./ProjectionStreamRevocation"

  run sameViewCommitSpendsSequenceTest = init.then(observe(0)).expect(not(PeerSequenceFollowsDisclosure))
}

module ReceiptAnchorsLease {
  import ProjectionStreamRevocation(MUTANT = "receive-time expiry", COALESCE = false).* from "./ProjectionStreamRevocation"

  run delayedReplyExtendsRevokedLeaseTest = init
    .then(challenge)
    .then(issue)
    .then(partition)
    .then(revoke)
    .then(tick)
    .then(tick)
    .then(reconnect)
    .then(receive)
    .expect(not(BoundedRevocation))
}

module HiddenCommitLags {
  import ProjectionStreamRevocation(MUTANT = "hidden commit lags", COALESCE = false).* from "./ProjectionStreamRevocation"

  run unchangedDisclosureOverflowsTest = init
    .then(observe(1))
    .then(observe(1))
    .expect(state.lagged)
}
