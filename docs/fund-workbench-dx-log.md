# Fund Workbench developer notes

## Phase 2 working observations

- The ownership scan flagged `Session::act_reviewed`, `RunKey` and `Run::with_request_key` in a downstream package. The control in `tools/v2_guard_ownership_cases.py` reproduced four errors. The focused command is `python3 -B tools/v2_guard_selftest.py --ownership`.
- Repeating `structural` on Desk raises a macro error. Children inherit the root profile. The verdict payload and its refusal also need structural admission, discovered only at Home open.
- A nested Trade and PositionLot under Desk under Fund compiled but Home opening reported “emitted rows require exclusive producer ownership”. The emission check compares the writer's outermost class to the immediate emitted owner. DeskAccount gives each directory entry its own address space. The link from that account to the directory entry cannot declare target_ability because the target is a class child.
- A single emitted SwapLeg table cannot have two producers. Separate pay and receive tables let each writer target the other atomically. NamedRef takes the naming scheme, and renewable_birth implements restoration after retirement.
- The public jobs host pushes leases via serve. HTTP has input, heartbeat, upload and completion routes, with no poll route. Remote packed completion uses Parts::encode and the family route. Both it and local complete_with enter the same complete_packed implementation.
- Session::act_reviewed consumes RunKey directly and constructs the keyed run internally. AnswerRef is untyped and takes a published recipe line. Supplied job and person rows use EntityRef and Draft::rely_on for commit-time standing.

### Schema and tracked reads

- The structural closure follows producer reads. Making the settlement account structural reached the period's weak run reference through the signoff recipe. Marking the job mandate structural also failed at compile time because it contains a `BlobField`. The fund directory stays structural. Settlement accounts are ordinary disclosure roots.
- A supplied answer is a settled row. A bound link from the period to the run failed Home validation. The period holds a justified weak reference and requires the run's standing at each action. The app guard also advises classifying the two answer subjects and the family owner. The answer and part derives reject `weak_ref` on those three fields. No ratchet was added.
- The disclosure owner cannot change. A rebook deletes and inserts in the same draft. Using only the ticket as the birth occurrence produced `DuplicateBirth` when rebooking a reinstated fill. Using the authored trade as the occurrence permits the ticket number to repeat. Rebooking a split preserves the two amounts as distinct new fills. The prior desk's hedges require a new choice.
- The rank declaration and the relation that partitions the topological order must both be present. A draft exposes reach directly. Bounded neighbor reads need the tracked `EditView` of `edit_ordered`. Rebooking probes both directions there before moving a trade.
- A field-only memo ceiling on the mark recipe caused `OutsideFootprint` on a reduction read. The recipe declares the reduction and field reads without narrowing its memo to fields. The preview that attempted the entire portfolio fold and reduction hit `ForeignView`. The blotter preview reads the settled trade value. A gesture saves that answer through the memo writer and adoption reuses it on the parent.
- The accepted display tracks quote deadlines through nested questions, including a cold memo hit. The deadline wakes the screen. The screen still has to decide what to show once the quote has expired.

### Custody and approvals

- The worker receives one length-prefixed WORTH binary assignment on a private pipe for each delivery. It contacts only the loopback HTTP custody endpoint. The bridge uses the host's owned `InlineBytes` for the lease. The declaration facade also exports a const-generic type with that name.
- A staged completion returned HTTP 503 when the destination branch lacked the protection required by the staging policy. The fixture installs distinct-approver protection before completing the staged job. Jobs owns fencing and reissue. The worker exchanges the current lease on every successful heartbeat.
- A close with one officer returns `AUTHZ_QUORUM_UNMET`. With two approvals a broken pick returns a gate refusal whose spec includes `broken_reference` and the hedge identity. The error variant for editing a broken reference is a different signal.
