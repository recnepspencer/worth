# Resumable blob staging

The manifest selects the durable upload offset. An exclusive writer can
publish one extra segment before the manifest advances. A restart releases
the writer's claim and leaves both durable selections in place. A deletion
first hides the manifest, then removes the selected prefix and any extra
segment, and finally removes the manifest.

```sh
quint run ResumableBlobStaging.qnt --main=ResumableBlobStagingChecked --backend=typescript --invariant=Safety --max-samples=1000 --max-steps=25 --out-itf=resumable.itf.json
quint run ResumableBlobStaging.qnt --main=ForeignAppend --backend=typescript --invariant=Custody --max-samples=1000 --max-steps=25
quint run ResumableBlobStaging.qnt --main=OffsetBeforeMedia --backend=typescript --invariant=DurableOffset --max-samples=1000 --max-steps=25
```

The last two runs must produce counterexamples. The wire court
`durable_append_survives_disconnect_and_cold_home_reopen` follows the
same create, append, disconnect, resume and finish transitions against a
Directory Home, and checks custody and offset refusals on the HTTP surface.
