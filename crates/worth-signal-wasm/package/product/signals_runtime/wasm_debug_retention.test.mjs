import assert from "node:assert/strict";
import test from "node:test";

test("1,000 WASM transactions leave no debug events", async () => {
  const { default: init, SignalRuntime } = await import("../../../pkg/raw_surface.js");
  await init();
  const runtime = new SignalRuntime();
  try {
    runtime.define_source({ id: "counter", initial: 0 });
    for (let value = 1; value <= 1_000; value++) {
      runtime.transaction([{ kind: "set", id: "counter", value }]);
    }
    assert.equal(runtime.read("counter"), 1_000);
    assert.deepEqual(runtime.take_debug_events(), []);
  } finally {
    runtime.free();
  }
});
