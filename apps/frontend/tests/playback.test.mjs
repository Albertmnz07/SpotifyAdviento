import assert from "node:assert/strict";
import test from "node:test";

import { onPlaybackUpdate, startPlayback } from "../dist/playback.js";

test("onPlaybackUpdate tracks progress and keeps playingDate on mid-track pause", () => {
  let state = startPlayback("2026-12-01");
  state = onPlaybackUpdate(state, { isPaused: false, position: 5000, duration: 30000 });
  assert.equal(state.playingDate, "2026-12-01");
  assert.equal(state.wasPlaying, true);

  state = onPlaybackUpdate(state, { isPaused: true, position: 5000, duration: 30000 });
  assert.equal(state.playingDate, "2026-12-01");
  assert.equal(state.isPaused, true);
});

test("onPlaybackUpdate resets playingDate when playback pauses near end of track", () => {
  let state = startPlayback("2026-12-02");
  state = onPlaybackUpdate(state, { isPaused: false, position: 29500, duration: 30000 });
  state = onPlaybackUpdate(state, { isPaused: true, position: 29700, duration: 30000 });

  assert.equal(state.playingDate, null);
  assert.equal(state.isPaused, true);
  assert.equal(state.wasPlaying, false);
});

test("onPlaybackUpdate resets playingDate when position rewinds to 0 after >1s playback", () => {
  let state = startPlayback("2026-12-03");
  state = onPlaybackUpdate(state, { isPaused: false, position: 29000, duration: 30000 });
  state = onPlaybackUpdate(state, { isPaused: true, position: 0, duration: 30000 });

  assert.equal(state.playingDate, null);
  assert.equal(state.wasPlaying, false);
});

test("onPlaybackUpdate ignores initial paused state before playback starts", () => {
  let state = startPlayback("2026-12-04");
  state = onPlaybackUpdate(state, { isPaused: true, position: 0, duration: 30000 });

  assert.equal(state.playingDate, "2026-12-04");
  assert.equal(state.wasPlaying, false);
});
