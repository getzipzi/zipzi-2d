import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
const [wasm, model, reference] = process.argv.slice(2);
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
const bindings = await import(pathToFileURL(resolve(wasm, "../host.js")));
const host = bindings.initSync({ module: readFileSync(wasm) });
const bytes = readFileSync(model);
const expected = readFileSync(reference);
assert.equal(host.zz_bytes(0xffffffff), -2);
const input = host.zz_bytes(bytes.length);
new Uint8Array(host.memory.buffer, host.zz_data(input), bytes.length).set(bytes);
const loaded = host.zz_load(input);
assert(loaded > 0);
assert.equal(host.zz_drop(input), 0);
const actors = [host.zz_actor(loaded), host.zz_actor(loaded)];
assert.equal(host.zz_drop(loaded), 0);
const out = host.zz_bytes(24);
for (const pass of [0, 1]) {
  for (const [i, actor] of actors.entries()) {
    const motion = i ^ pass;
    assert.equal(host.zz_select(actor, motion), 0);
    assert.equal(host.zz_advance_to(actor, 0.5), 24);
    assert.equal(host.zz_copy_xy(actor, out), 24);
    host.memory.grow(1);
    const view = new Uint8Array(host.memory.buffer, host.zz_data(out), 24);
    assert.deepEqual(Buffer.from(view), expected.subarray(motion * 24, (motion + 1) * 24));
  }
}
for (const handle of [...actors, out]) {
  assert.equal(host.zz_drop(handle), 0);
  assert.equal(host.zz_drop(handle), -1);
}
