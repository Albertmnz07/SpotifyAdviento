import assert from "node:assert/strict";
import test from "node:test";

import {
  INITIAL_PLAYBACK_SLICE,
  UNAVAILABLE_TRACK_NOTICE,
  onPlaybackUpdate,
  resolveDiscoveredDayActivation,
  startPlayback,
} from "../dist/playback.js";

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

test("resolveDiscoveredDayActivation falls back without playing embed for unavailable track", () => {
  const activation = resolveDiscoveredDayActivation({
    date: "2026-12-05",
    track: {
      spotify_track_id: "7qiZfU4dY1lWllzX7mPBI3",
      title: "Removed Track",
      artist: "Cached Artist",
      cover_url: "https://i.scdn.co/image/cached",
      is_available: false,
      spotify_uri: "spotify:track:7qiZfU4dY1lWllzX7mPBI3",
      spotify_url: "https://open.spotify.com/track/7qiZfU4dY1lWllzX7mPBI3",
    },
  });

  assert.deepEqual(activation.playback, INITIAL_PLAYBACK_SLICE);
  assert.equal(activation.shouldPlayEmbed, false);
  assert.equal(activation.hideEmbedMount, true);
  assert.equal(activation.unavailableNotice, UNAVAILABLE_TRACK_NOTICE);
});

test("resolveDiscoveredDayActivation resumes embed playback for available track after unavailable day", () => {
  const unavailable = resolveDiscoveredDayActivation({
    date: "2026-12-05",
    track: {
      spotify_track_id: "7qiZfU4dY1lWllzX7mPBI3",
      title: "Removed Track",
      artist: "Cached Artist",
      cover_url: "https://i.scdn.co/image/cached",
      is_available: false,
      spotify_uri: "spotify:track:7qiZfU4dY1lWllzX7mPBI3",
      spotify_url: "https://open.spotify.com/track/7qiZfU4dY1lWllzX7mPBI3",
    },
  });
  assert.equal(unavailable.shouldPlayEmbed, false);

  const available = resolveDiscoveredDayActivation({
    date: "2026-12-06",
    track: {
      spotify_track_id: "4cOdK2wGLETKBW3PvgPWqT",
      title: "Working Track",
      artist: "Working Artist",
      cover_url: "https://i.scdn.co/image/working",
      is_available: true,
      spotify_uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT",
      spotify_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
    },
  });

  assert.equal(available.playback.playingDate, "2026-12-06");
  assert.equal(available.playback.isPaused, false);
  assert.equal(available.shouldPlayEmbed, true);
  assert.equal(available.hideEmbedMount, false);
  assert.equal(available.unavailableNotice, null);
});
