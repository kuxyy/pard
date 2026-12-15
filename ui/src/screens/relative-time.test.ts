import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  compactRelativeTime,
  formatDuration,
  formatRunTimestamp,
  formatStepDuration,
  verboseRelativeTime,
} from "./relative-time.ts";

const NOW = Date.parse("2026-12-13T21:00:00Z");

describe("compactRelativeTime", () => {
  it("formats seconds, minutes, hours, days, and older dates", () => {
    assert.equal(compactRelativeTime("2026-12-13T20:59:51Z", NOW), "9s");
    assert.equal(compactRelativeTime("2026-12-13T20:08:00Z", NOW), "52m");
    assert.equal(compactRelativeTime("2026-12-13T18:00:00Z", NOW), "3h");
    assert.equal(compactRelativeTime("2026-12-11T21:00:00Z", NOW), "2d");
    assert.equal(compactRelativeTime("2026-12-01T12:00:00Z", NOW), "Dec 1");
    assert.equal(compactRelativeTime("2025-12-01T12:00:00Z", NOW), "Dec 1, 2025");
    assert.equal(compactRelativeTime("not-a-date", NOW), "");
  });
});

describe("verboseRelativeTime", () => {
  it("formats GitHub-style relative ages across ranges", () => {
    assert.equal(verboseRelativeTime("2026-12-13T20:59:40Z", NOW), "just now");
    assert.equal(verboseRelativeTime("2026-12-13T20:59:00Z", NOW), "1 minute ago");
    assert.equal(verboseRelativeTime("2026-12-13T20:48:00Z", NOW), "12 minutes ago");
    assert.equal(verboseRelativeTime("2026-12-13T20:00:00Z", NOW), "1 hour ago");
    assert.equal(verboseRelativeTime("2026-12-13T03:00:00Z", NOW), "18 hours ago");
    assert.equal(verboseRelativeTime("2026-12-11T21:00:00Z", NOW), "2 days ago");
    assert.equal(verboseRelativeTime("2026-11-29T21:00:00Z", NOW), "2 weeks ago");
    assert.equal(verboseRelativeTime("2026-09-13T21:00:00Z", NOW), "3 months ago");
    assert.equal(verboseRelativeTime("2024-12-13T21:00:00Z", NOW), "2 years ago");
  });
});

describe("formatRunTimestamp", () => {
  it("switches from relative minutes to Today/Yesterday and short date", () => {
    assert.equal(formatRunTimestamp("2026-12-13T20:48:00Z", NOW, "UTC"), "12 minutes ago");
    assert.equal(formatRunTimestamp("2026-12-13T17:08:00Z", NOW, "UTC"), "Today at 5:08 PM");
    assert.equal(formatRunTimestamp("2026-12-12T17:46:00Z", NOW, "UTC"), "Yesterday at 5:46 PM");
    assert.equal(formatRunTimestamp("2026-12-10T17:04:00Z", NOW, "UTC"), "Dec 10, 5:04 PM");
    assert.equal(formatRunTimestamp("2025-12-10T17:04:00Z", NOW, "UTC"), "Dec 10, 2025, 5:04 PM");
  });
});

describe("formatDuration and formatStepDuration", () => {
  it("formats elapsed durations concisely", () => {
    assert.equal(formatDuration(null), "—");
    assert.equal(formatDuration(0), "0s");
    assert.equal(formatDuration(1_000), "1s");
    assert.equal(formatDuration(35_000), "35s");
    assert.equal(formatDuration(120_000), "2m");
    assert.equal(formatDuration((16 * 60 + 42) * 1_000), "16m 42s");
    assert.equal(formatDuration((65 * 60) * 1_000), "1h 5m");
  });

  it("computes step durations from start and end timestamps", () => {
    assert.equal(formatStepDuration(null, null), "");
    assert.equal(formatStepDuration("2026-12-13T20:00:00Z", "2026-12-13T20:00:00Z"), "0s");
    assert.equal(formatStepDuration("2026-12-13T20:00:00Z", "2026-12-13T20:00:35Z"), "35s");
    assert.equal(formatStepDuration("2026-12-13T20:00:00Z", "2026-12-13T20:05:00Z"), "5m");
    assert.equal(formatStepDuration("2026-12-13T20:59:50Z", null, NOW), "10s");
  });
});
