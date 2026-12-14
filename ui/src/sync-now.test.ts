import { test } from "node:test";
import assert from "node:assert/strict";

import { SYNC_NOW_MIN_MS, SyncNow } from "./sync-now.ts";

/** A promise settled by the test. */
function later() {
  let resolve: () => void = () => {};
  let reject: (e: unknown) => void = () => {};
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

test("Sync now asks the engine once, says syncing until the engine and the minimum time are done", async () => {
  const engine = later();
  const minimum = later();
  let asked = 0;
  const waited: number[] = [];
  const sync = new SyncNow(
    () => {
      asked += 1;
      return engine.promise;
    },
    (ms) => {
      waited.push(ms);
      return minimum.promise;
    },
  );
  const seen: boolean[] = [];
  sync.subscribe(() => seen.push(sync.isSyncing()));

  const run = sync.run();
  assert.equal(sync.isSyncing(), true);
  await sync.run();
  assert.equal(asked, 1, "a second press while syncing is not sent again");
  assert.deepEqual(waited, [SYNC_NOW_MIN_MS]);

  engine.resolve();
  await Promise.resolve();
  assert.equal(sync.isSyncing(), true, "still syncing until the minimum time passed");
  minimum.resolve();
  await run;
  assert.equal(sync.isSyncing(), false);
  assert.deepEqual(seen, [true, false]);
});

test("a failed Sync now clears the syncing state", async () => {
  const sync = new SyncNow(
    () => Promise.reject(new Error("engine gone")),
    () => Promise.resolve(),
  );
  await sync.run();
  assert.equal(sync.isSyncing(), false);
});
