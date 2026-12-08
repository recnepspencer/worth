# HTTP admission and shutdown

Request admission, permit custody, and the transition to draining share
one ordering. In-flight calls keep their permits until the synchronous
owner leaves. The wire drain starts after the fence and sends HTTP/1.1
`Connection: close` or HTTP/2 `GOAWAY`. Forced drain cancels the live
request tokens and closes transport connections. Cancellation can leave
a worker alive until it reaches a stop point.

The bounded model checks the fence, capacity, cancellation, and wire
ordering. The mutant admits work on the far side of the fence. The drain
court records the production admission count, readiness, observed HTTP
close and GOAWAY, and late refusal in an ITF trace.

```sh
python tools/quint/run_quint.py check specs/quint/http_admission_shutdown/HttpAdmissionShutdown.qnt HttpAdmissionChecked invariant --samples 1000 --steps 24 --verify 8
python tools/quint/run_quint.py refute specs/quint/http_admission_shutdown/HttpAdmissionMutant.qnt HttpAdmissionMutant noNewLeaseAfterFence --verify 4
WORTH_HTTP_TRACE_DIR=/tmp/worth-http-itf cargo test --locked --manifest-path workspaces/worth-net/Cargo.toml -p worth-net-courts --test http
python tools/quint/run_quint.py trace specs/quint/http_admission_shutdown/HttpAdmissionTrace.qnt /tmp/worth-http-itf/http-drain.itf.json
python specs/proof_mirror_check.py
```
