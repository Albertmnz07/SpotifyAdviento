import type { ApiError, CreatorTrack, CreatorTrackSearchResponse } from "./contracts/api.js";
import { createElement } from "./dom.js";
import { parseTrackInput } from "./track-input.js";

const SEARCH_DEBOUNCE_MS = 300;

type LookupFailure = { ok: false; status: number; message: string; retry: boolean };
type LookupResult<T> = { ok: true; value: T } | LookupFailure;

function mapLookup<T, U>(result: LookupResult<T>, map: (value: T) => U): LookupResult<U> {
  return result.ok ? { ok: true, value: map(result.value) } : result;
}

async function readApiError(response: Response): Promise<ApiError | null> {
  try {
    return (await response.json()) as ApiError;
  } catch {
    return null;
  }
}

function failureMessage(response: Response, error: ApiError | null): LookupFailure {
  const status = response.status;
  if (status === 429 || error?.code === "RATE_LIMITED") {
    const retryAfter = response.headers.get("Retry-After");
    const wait = retryAfter ? ` Try again in ${retryAfter}s.` : " Please wait a moment.";
    return { ok: false, status, retry: true, message: `Too many Spotify requests.${wait}` };
  }
  if (status === 502 || error?.code === "SPOTIFY_UPSTREAM_ERROR") {
    return {
      ok: false,
      status,
      retry: true,
      message: "Spotify is temporarily unavailable. Please try again.",
    };
  }
  if (status === 404) {
    return {
      ok: false,
      status,
      retry: false,
      message: "That track could not be found on Spotify.",
    };
  }
  if (status === 401) {
    return {
      ok: false,
      status,
      retry: false,
      message: "Your Creator session expired. Please sign in again.",
    };
  }
  return {
    ok: false,
    status,
    retry: true,
    message: error?.message ?? "Something went wrong looking up tracks. Please try again.",
  };
}

async function getJson<T>(url: string, signal: AbortSignal): Promise<LookupResult<T>> {
  const response = await fetch(url, {
    method: "GET",
    credentials: "same-origin",
    headers: { Accept: "application/json" },
    signal,
  });
  if (response.ok) {
    return { ok: true, value: (await response.json()) as T };
  }
  return failureMessage(response, await readApiError(response));
}

export async function searchTracks(
  query: string,
  signal: AbortSignal,
): Promise<LookupResult<CreatorTrack[]>> {
  const result = await getJson<CreatorTrackSearchResponse>(
    `/api/creator/tracks/search?q=${encodeURIComponent(query)}`,
    signal,
  );
  return result.ok ? { ok: true, value: result.value.tracks } : result;
}

export async function fetchTrack(
  id: string,
  signal: AbortSignal,
): Promise<LookupResult<CreatorTrack>> {
  return getJson<CreatorTrack>(`/api/creator/tracks/${encodeURIComponent(id)}`, signal);
}

function renderTrackItem(
  track: CreatorTrack,
  onSelectTrack?: (track: CreatorTrack) => void,
): HTMLLIElement {
  const item = createElement(
    "li",
    onSelectTrack ? "track-result track-result-selectable" : "track-result",
  );

  const cover = createElement("img", "track-cover");
  cover.src = track.cover_url;
  cover.alt = `Cover artwork for ${track.album}`;
  cover.width = 56;
  cover.height = 56;
  cover.loading = "lazy";
  cover.referrerPolicy = "no-referrer";

  const text = createElement("div", "track-text");
  text.append(
    createElement("p", "track-title", track.title),
    createElement("p", "track-artist", track.artist),
    createElement("p", "track-album", track.album),
  );

  if (onSelectTrack) {
    const button = createElement("button", "track-result-button");
    button.type = "button";
    const selectHint = createElement("span", "track-select-pill", "Assign");
    button.append(cover, text, selectHint);
    button.addEventListener("click", () => {
      onSelectTrack(track);
    });
    item.append(button);
  } else {
    item.append(cover, text);
  }
  return item;
}

export interface TrackSearchOptions {
  onUnauthorized: () => void;
  onSelectTrack?: (track: CreatorTrack) => void;
}

export interface TrackSearchHandle {
  element: HTMLElement;
  focusInput: () => void;
  reset: () => void;
}

/**
 * Hybrid search-or-link input: free text is searched (debounced); Spotify track
 * URLs/URIs are resolved directly; other Spotify links are rejected client-side.
 */
export function createTrackSearch(options: TrackSearchOptions): TrackSearchHandle {
  const { onUnauthorized, onSelectTrack } = options;
  const section = createElement("section", "track-search");

  const field = createElement("div", "auth-field");
  const label = createElement("label", "auth-label", "Find a Track");
  label.htmlFor = "track-search-input";
  const input = createElement("input", "auth-input");
  input.id = "track-search-input";
  input.type = "search";
  input.autocomplete = "off";
  input.spellcheck = false;
  input.placeholder = "Search by title or artist, or paste a Spotify track link";
  field.append(label, input);

  const feedback = createElement("p", "auth-error");
  feedback.setAttribute("role", "alert");
  feedback.hidden = true;
  const retryButton = createElement("button", "retry-button", "Try again");
  retryButton.type = "button";
  retryButton.hidden = true;

  const status = createElement("p", "shell-meta");
  status.setAttribute("aria-live", "polite");
  const results = createElement("ul", "track-results");

  section.append(field, feedback, retryButton, status, results);

  let timer: ReturnType<typeof setTimeout> | undefined;
  let inflight: AbortController | undefined;

  function clearOutput(): void {
    feedback.hidden = true;
    feedback.textContent = "";
    retryButton.hidden = true;
    status.textContent = "";
    results.replaceChildren();
  }

  function showFailure(failure: LookupFailure): void {
    results.replaceChildren();
    status.textContent = "";
    feedback.textContent = failure.message;
    feedback.hidden = false;
    retryButton.hidden = !failure.retry;
    if (failure.status === 401) {
      onUnauthorized();
    }
  }

  function showTracks(tracks: CreatorTrack[]): void {
    results.replaceChildren(...tracks.map((track) => renderTrackItem(track, onSelectTrack)));
    status.textContent =
      tracks.length === 0
        ? "No tracks found. Try different words or paste a Spotify track link."
        : `${tracks.length} track${tracks.length === 1 ? "" : "s"} found.`;
  }

  async function run(): Promise<void> {
    inflight?.abort();
    const parsed = parseTrackInput(input.value);
    clearOutput();

    if (parsed.kind === "empty") {
      return;
    }
    if (parsed.kind === "invalid") {
      feedback.textContent = parsed.message;
      feedback.hidden = false;
      return;
    }

    const controller = new AbortController();
    inflight = controller;
    status.textContent = parsed.kind === "track" ? "Looking up track..." : "Searching...";

    try {
      const result: LookupResult<CreatorTrack[]> =
        parsed.kind === "track"
          ? mapLookup(await fetchTrack(parsed.id, controller.signal), (track) => [track])
          : await searchTracks(parsed.query, controller.signal);
      if (controller.signal.aborted) {
        return;
      }
      if (result.ok) {
        showTracks(result.value);
      } else {
        showFailure(result);
      }
    } catch {
      if (controller.signal.aborted) {
        return;
      }
      showFailure({
        ok: false,
        status: 0,
        retry: true,
        message: "Could not reach the server. Please check your connection and try again.",
      });
    }
  }

  input.addEventListener("input", () => {
    clearTimeout(timer);
    inflight?.abort();
    const parsed = parseTrackInput(input.value);
    if (parsed.kind === "search") {
      clearOutput();
      status.textContent = "Searching...";
      timer = setTimeout(() => void run(), SEARCH_DEBOUNCE_MS);
    } else {
      void run();
    }
  });

  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      clearTimeout(timer);
      void run();
    }
  });

  retryButton.addEventListener("click", () => {
    clearTimeout(timer);
    void run();
  });

  return {
    element: section,
    focusInput: () => {
      input.focus();
    },
    reset: () => {
      clearTimeout(timer);
      inflight?.abort();
      input.value = "";
      clearOutput();
    },
  };
}
