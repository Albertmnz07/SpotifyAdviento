import assert from "node:assert/strict";
import { test } from "node:test";

import { parseTrackInput } from "../dist/track-input.js";

const ID = "4uLU6hMCjMI75M1A2tKUQC";

test("empty and whitespace input is empty", () => {
  assert.deepEqual(parseTrackInput(""), { kind: "empty" });
  assert.deepEqual(parseTrackInput("   "), { kind: "empty" });
});

test("free text becomes a trimmed search query", () => {
  assert.deepEqual(parseTrackInput("  bohemian rhapsody "), {
    kind: "search",
    query: "bohemian rhapsody",
  });
  assert.deepEqual(parseTrackInput("https://example.com/track/" + ID), {
    kind: "search",
    query: "https://example.com/track/" + ID,
  });
});

test("track URIs and URLs resolve directly", () => {
  const expected = { kind: "track", id: ID };
  for (const input of [
    `spotify:track:${ID}`,
    `https://open.spotify.com/track/${ID}`,
    `https://open.spotify.com/track/${ID}?si=abcdef123`,
    `https://open.spotify.com/intl-es/track/${ID}?si=abc`,
    `https://open.spotify.com/intl-pt-br/track/${ID}`,
    `  http://open.spotify.com/track/${ID}/  `,
  ]) {
    assert.deepEqual(parseTrackInput(input), expected, input);
  }
});

test("non-track Spotify links are rejected immediately", () => {
  for (const input of [
    `https://open.spotify.com/album/${ID}`,
    `https://open.spotify.com/intl-es/artist/${ID}?si=x`,
    `https://open.spotify.com/playlist/${ID}`,
    `spotify:album:${ID}`,
    `spotify:artist:${ID}`,
    "https://open.spotify.com/",
    "https://spotify.link/abc123",
  ]) {
    assert.equal(parseTrackInput(input).kind, "invalid", input);
  }
});

test("malformed track ids are rejected", () => {
  for (const input of [
    "spotify:track:short",
    "https://open.spotify.com/track/short",
    `https://open.spotify.com/track/${ID}/extra`,
  ]) {
    assert.equal(parseTrackInput(input).kind, "invalid", input);
  }
});
