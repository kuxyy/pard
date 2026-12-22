import { test } from "node:test";
import assert from "node:assert/strict";
import { createLeaveGuards, type LeaveGuard } from "./leave-guard.ts";

/** A page with text being edited, that writes down what it was asked. */
function editor(dirty: boolean) {
  const log: string[] = [];
  let pending: (() => void) | null = null;
  const guard: LeaveGuard = {
    dirty: () => dirty,
    ask: (go) => {
      log.push("ask");
      pending = go;
    },
    close: () => log.push("close"),
  };
  return { guard, log, discard: () => pending?.() };
}

test("nobody editing: leaving just goes", () => {
  const guards = createLeaveGuards();
  let went = 0;
  guards.leave(() => went++);
  assert.equal(went, 1);
});

test("an untouched text closes first, then goes", () => {
  const guards = createLeaveGuards();
  const { guard, log } = editor(false);
  guards.register(guard);
  guards.leave(() => log.push("go"));
  assert.deepEqual(log, ["close", "go"]);
});

test("changed text asks and stays; the way out runs only once it is discarded", () => {
  const guards = createLeaveGuards();
  const { guard, log, discard } = editor(true);
  guards.register(guard);
  guards.leave(() => log.push("go"));
  assert.deepEqual(log, ["ask"]);
  discard();
  assert.deepEqual(log, ["ask", "go"]);
});

test("the latest editor answers, and taking one away leaves the other", () => {
  const guards = createLeaveGuards();
  const first = editor(true);
  const second = editor(true);
  guards.register(first.guard);
  const drop = guards.register(second.guard);
  guards.leave(() => {});
  assert.deepEqual([first.log, second.log], [[], ["ask"]]);
  drop();
  guards.leave(() => {});
  assert.deepEqual([first.log, second.log], [["ask"], ["ask"]]);
});

test("an old editor taken away late does not take the new one with it", () => {
  const guards = createLeaveGuards();
  const old = editor(true);
  const current = editor(true);
  const dropOld = guards.register(old.guard);
  guards.register(current.guard);
  dropOld();
  dropOld();
  guards.leave(() => {});
  assert.deepEqual([old.log, current.log], [[], ["ask"]]);
});
