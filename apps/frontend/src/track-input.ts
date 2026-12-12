export type TrackInput =
  | { kind: "empty" }
  | { kind: "search"; query: string }
  | { kind: "track"; id: string }
  | { kind: "invalid"; message: string };

const TRACK_ID = /^[A-Za-z0-9]{22}$/;
const INTL_SEGMENT = /^intl-[a-z]{2,3}(?:-[a-z0-9]+)?$/i;
const SPOTIFY_URI_PREFIX = /^spotify:/i;
const SPOTIFY_HOSTS = new Set(["open.spotify.com", "play.spotify.com"]);

export const NON_TRACK_MESSAGE =
  "Only Spotify track links are supported. Paste a track link, or search by title or artist.";
export const BAD_TRACK_MESSAGE =
  "That doesn't look like a valid Spotify track link. Check the link and try again.";

function invalid(message: string): TrackInput {
  return { kind: "invalid", message };
}

function parseSpotifyUri(value: string): TrackInput {
  const parts = value.split(":");
  if (parts[1]?.toLowerCase() === "track") {
    const id = parts[2];
    return id !== undefined && parts.length === 3 && TRACK_ID.test(id)
      ? { kind: "track", id }
      : invalid(BAD_TRACK_MESSAGE);
  }
  return invalid(NON_TRACK_MESSAGE);
}

function parseSpotifyUrl(url: URL): TrackInput {
  const segments = url.pathname.split("/").filter((segment) => segment.length > 0);
  const first = segments[0];
  if (first !== undefined && INTL_SEGMENT.test(first)) {
    segments.shift();
  }

  if (segments[0]?.toLowerCase() !== "track") {
    return invalid(NON_TRACK_MESSAGE);
  }
  const id = segments[1];
  return id !== undefined && segments.length === 2 && TRACK_ID.test(id)
    ? { kind: "track", id }
    : invalid(BAD_TRACK_MESSAGE);
}

/**
 * Classifies hybrid input: a `spotify:track:{id}` URI or open.spotify.com track URL
 * (optionally with `/intl-xx/` and query string) resolves directly; other Spotify
 * links are rejected; anything else is a free-text search query.
 */
export function parseTrackInput(raw: string): TrackInput {
  const value = raw.trim();
  if (value.length === 0) {
    return { kind: "empty" };
  }

  if (SPOTIFY_URI_PREFIX.test(value)) {
    return parseSpotifyUri(value);
  }

  if (/^https?:\/\//i.test(value)) {
    let url: URL;
    try {
      url = new URL(value);
    } catch {
      return { kind: "search", query: value };
    }
    if (SPOTIFY_HOSTS.has(url.hostname.toLowerCase())) {
      return parseSpotifyUrl(url);
    }
    if (url.hostname.toLowerCase() === "spotify.link" || url.hostname.endsWith(".spotify.link")) {
      return invalid(NON_TRACK_MESSAGE);
    }
  }

  return { kind: "search", query: value };
}
