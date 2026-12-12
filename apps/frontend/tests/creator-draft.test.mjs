import assert from "node:assert/strict";
import test from "node:test";

import {
  DEFAULT_CALENDAR_TITLE,
  DEFAULT_TIMEZONE,
  buildPublishRequest,
  enumerateDateRange,
  evaluateDraftReadiness,
  findDuplicateTrackDates,
  parseStoredDraft,
  serializeDraft,
} from "../dist/creator-draft.js";

const TRACK_A = {
  spotify_track_id: "4uLU6hMCjMI75M1A2tKUQC",
  title: "Track A",
  artist: "Artist A",
  album: "Album A",
  cover_url: "https://i.scdn.co/image/a",
  spotify_uri: "spotify:track:4uLU6hMCjMI75M1A2tKUQC",
  spotify_url: "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC",
};

const TRACK_B = {
  spotify_track_id: "11dFghVXANMlKmJXsNCbNl",
  title: "Track B",
  artist: "Artist B",
  album: "Album B",
  cover_url: "https://i.scdn.co/image/b",
  spotify_uri: "spotify:track:11dFghVXANMlKmJXsNCbNl",
  spotify_url: "https://open.spotify.com/track/11dFghVXANMlKmJXsNCbNl",
};

test("enumerateDateRange handles single-day, leap-year, cross-year, and 31-day boundary", () => {
  const single = enumerateDateRange("2026-12-01", "2026-12-01");
  assert.deepEqual(single, { ok: true, dates: ["2026-12-01"] });

  const leap = enumerateDateRange("2020-02-28", "2020-03-01");
  assert.deepEqual(leap, { ok: true, dates: ["2020-02-28", "2020-02-29", "2020-03-01"] });

  const maxSpan = enumerateDateRange("2026-12-15", "2027-01-14");
  assert.equal(maxSpan.ok, true);
  if (maxSpan.ok) {
    assert.equal(maxSpan.dates.length, 31);
    assert.equal(maxSpan.dates[0], "2026-12-15");
    assert.equal(maxSpan.dates[30], "2027-01-14");
  }
});

test("enumerateDateRange rejects reversed, >31-day, and invalid dates", () => {
  assert.equal(enumerateDateRange("2026-12-05", "2026-12-04").ok, false);
  assert.equal(enumerateDateRange("2026-12-01", "2027-01-01").ok, false);
  assert.equal(enumerateDateRange("2026-02-30", "2026-03-01").ok, false);
  assert.equal(enumerateDateRange("", "2026-12-01").ok, false);
});

test("findDuplicateTrackDates flags only in-range duplicate tracks without blocking publish", () => {
  const draft = {
    title: "  ",
    timezone: DEFAULT_TIMEZONE,
    startDate: "2026-12-01",
    endDate: "2026-12-03",
    assignments: {
      "2026-12-01": TRACK_A,
      "2026-12-02": TRACK_B,
      "2026-12-03": TRACK_A,
      // Out-of-range assignment should not cause 12-02 to be flagged as duplicate.
      "2026-12-04": TRACK_B,
    },
  };

  const duplicates = findDuplicateTrackDates(
    ["2026-12-01", "2026-12-02", "2026-12-03"],
    draft.assignments,
  );
  assert.deepEqual([...duplicates].sort(), ["2026-12-01", "2026-12-03"]);

  const readiness = evaluateDraftReadiness(draft);
  assert.equal(readiness.assignedCount, 3);
  assert.equal(readiness.totalCount, 3);
  assert.equal(readiness.canPublish, true);
  assert.equal(readiness.effectiveTitle, DEFAULT_CALENDAR_TITLE);
});

test("evaluateDraftReadiness disables publish when incomplete or title exceeds 80 chars", () => {
  const incomplete = evaluateDraftReadiness({
    title: "My Mix",
    timezone: "Europe/Madrid",
    startDate: "2026-12-01",
    endDate: "2026-12-02",
    assignments: { "2026-12-01": TRACK_A },
  });
  assert.equal(incomplete.assignedCount, 1);
  assert.equal(incomplete.totalCount, 2);
  assert.equal(incomplete.canPublish, false);

  const tooLongTitle = evaluateDraftReadiness({
    title: "x".repeat(81),
    timezone: "Europe/Madrid",
    startDate: "2026-12-01",
    endDate: "2026-12-01",
    assignments: { "2026-12-01": TRACK_A },
  });
  assert.equal(tooLongTitle.canPublish, false);
  assert.ok(tooLongTitle.titleError);
});

test("buildPublishRequest sends only settings and in-range (date, spotify_track_id) pairs", () => {
  const request = buildPublishRequest({
    title: "  Holiday Mix  ",
    timezone: "America/New_York",
    startDate: "2026-12-31",
    endDate: "2027-01-01",
    assignments: {
      "2026-12-31": TRACK_A,
      "2027-01-01": TRACK_B,
      "2027-01-02": TRACK_A,
    },
  });

  assert.deepEqual(request, {
    title: "Holiday Mix",
    timezone: "America/New_York",
    start_date: "2026-12-31",
    end_date: "2027-01-01",
    days: [
      { date: "2026-12-31", spotify_track_id: TRACK_A.spotify_track_id },
      { date: "2027-01-01", spotify_track_id: TRACK_B.spotify_track_id },
    ],
  });
});

test("serializeDraft and parseStoredDraft round-trip valid drafts and ignore corrupt JSON", () => {
  const original = {
    title: "Winter",
    timezone: "Europe/Madrid",
    startDate: "2026-12-01",
    endDate: "2026-12-02",
    assignments: { "2026-12-01": TRACK_A },
  };

  const parsed = parseStoredDraft(serializeDraft(original));
  assert.deepEqual(parsed, original);
  assert.equal(parseStoredDraft("{not json"), null);
  assert.equal(parseStoredDraft(JSON.stringify({ wrong: true })), null);
});
