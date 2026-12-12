import type { DiscoveredCalendarDay } from "./contracts/api.js";

export const UNAVAILABLE_TRACK_NOTICE = "This Track is currently unavailable on Spotify.";

export interface DiscoveredDayActivation {
  readonly playback: PlaybackSlice;
  readonly shouldPlayEmbed: boolean;
  readonly hideEmbedMount: boolean;
  readonly unavailableNotice: string | null;
}

export interface PlaybackSlice {
  playingDate: string | null;
  isPaused: boolean;
  positionMs: number;
  durationMs: number;
  wasPlaying: boolean;
}

export interface PlaybackUpdateEvent {
  isPaused: boolean;
  position: number;
  duration: number;
}

export const INITIAL_PLAYBACK_SLICE: PlaybackSlice = {
  playingDate: null,
  isPaused: true,
  positionMs: 0,
  durationMs: 0,
  wasPlaying: false,
};

export function startPlayback(date: string): PlaybackSlice {
  return {
    playingDate: date,
    isPaused: false,
    positionMs: 0,
    durationMs: 0,
    wasPlaying: false,
  };
}

export function resolveDiscoveredDayActivation(
  discoveredDay: Pick<DiscoveredCalendarDay, "date" | "track">,
): DiscoveredDayActivation {
  if (!discoveredDay.track.is_available) {
    return {
      playback: INITIAL_PLAYBACK_SLICE,
      shouldPlayEmbed: false,
      hideEmbedMount: true,
      unavailableNotice: UNAVAILABLE_TRACK_NOTICE,
    };
  }

  return {
    playback: startPlayback(discoveredDay.date),
    shouldPlayEmbed: true,
    hideEmbedMount: false,
    unavailableNotice: null,
  };
}

export function onPlaybackUpdate(state: PlaybackSlice, event: PlaybackUpdateEvent): PlaybackSlice {
  const nearEnd = event.duration > 0 && event.position >= event.duration - 400;
  const ended =
    state.playingDate !== null &&
    state.wasPlaying &&
    event.isPaused &&
    (nearEnd || (event.position === 0 && state.positionMs > 1000));

  if (ended) {
    return {
      playingDate: null,
      isPaused: true,
      positionMs: event.position,
      durationMs: event.duration,
      wasPlaying: false,
    };
  }

  return {
    ...state,
    isPaused: event.isPaused,
    positionMs: event.position,
    durationMs: event.duration,
    wasPlaying: state.wasPlaying || !event.isPaused,
  };
}

interface SpotifyPlaybackUpdatePayload {
  data?: {
    isPaused?: boolean;
    position?: number;
    duration?: number;
  };
}

interface SpotifyEmbedController {
  loadUri: (uri: string) => void;
  play: () => void;
  pause: () => void;
  destroy?: () => void;
  addListener: (event: string, listener: (event: SpotifyPlaybackUpdatePayload) => void) => void;
}

interface SpotifyIframeApi {
  createController: (
    element: HTMLElement,
    options: { width: string; height: string; uri: string },
    callback: (controller: SpotifyEmbedController) => void,
  ) => void;
}

declare global {
  interface Window {
    onSpotifyIframeApiReady?: (api: SpotifyIframeApi) => void;
  }
}

const SPOTIFY_IFRAME_API_SRC = "https://open.spotify.com/embed/iframe-api/v1";

let iframeApiPromise: Promise<SpotifyIframeApi> | null = null;

function loadSpotifyIframeApi(): Promise<SpotifyIframeApi> {
  if (iframeApiPromise) {
    return iframeApiPromise;
  }

  iframeApiPromise = new Promise<SpotifyIframeApi>((resolve) => {
    const previousHandler = window.onSpotifyIframeApiReady;
    window.onSpotifyIframeApiReady = (api: SpotifyIframeApi) => {
      if (previousHandler) {
        previousHandler(api);
      }
      resolve(api);
    };

    const existingScript = document.querySelector<HTMLScriptElement>(
      `script[src="${SPOTIFY_IFRAME_API_SRC}"]`,
    );
    if (!existingScript) {
      const script = document.createElement("script");
      script.src = SPOTIFY_IFRAME_API_SRC;
      script.async = true;
      document.head.append(script);
    }
  });

  return iframeApiPromise;
}

function teardownController(controller: SpotifyEmbedController): void {
  try {
    controller.pause();
    controller.destroy?.();
  } catch {
    // Ignore teardown errors on stale or already-detached controllers.
  }
}

export class SpotifyEmbedManager {
  private activeController: SpotifyEmbedController | null = null;
  private activeWeekIndex: number | null = null;
  private activeMountEl: HTMLElement | null = null;
  private requestId = 0;
  private onPlaybackUpdateCb: ((event: PlaybackUpdateEvent) => void) | null = null;

  public preload(): void {
    void loadSpotifyIframeApi();
  }

  public playInMount(
    mountEl: HTMLElement,
    weekIndex: number,
    spotifyUri: string,
    onUpdate: (event: PlaybackUpdateEvent) => void,
  ): void {
    this.onPlaybackUpdateCb = onUpdate;

    if (
      this.activeController &&
      this.activeWeekIndex === weekIndex &&
      this.activeMountEl === mountEl &&
      mountEl.isConnected
    ) {
      this.activeController.loadUri(spotifyUri);
      this.activeController.play();
      return;
    }

    this.destroyController();
    this.requestId += 1;
    const currentRequestId = this.requestId;

    const target = document.createElement("div");
    mountEl.replaceChildren(target);
    this.activeMountEl = mountEl;
    this.activeWeekIndex = weekIndex;

    void loadSpotifyIframeApi().then((api) => {
      if (currentRequestId !== this.requestId || !mountEl.isConnected) {
        return;
      }

      api.createController(
        target,
        {
          width: "100%",
          height: "152",
          uri: spotifyUri,
        },
        (controller) => {
          if (currentRequestId !== this.requestId || !mountEl.isConnected) {
            teardownController(controller);
            return;
          }

          this.activeController = controller;
          controller.addListener("playback_update", (payload) => {
            if (currentRequestId !== this.requestId) {
              return;
            }
            const data = payload.data ?? {};
            this.onPlaybackUpdateCb?.({
              isPaused: Boolean(data.isPaused),
              position: Number(data.position ?? 0),
              duration: Number(data.duration ?? 0),
            });
          });
          controller.play();
        },
      );
    });
  }

  public stop(): void {
    this.requestId += 1;
    this.destroyController();
    this.onPlaybackUpdateCb = null;
  }

  private destroyController(): void {
    if (this.activeController) {
      teardownController(this.activeController);
      this.activeController = null;
    }
    if (this.activeMountEl) {
      this.activeMountEl.replaceChildren();
      this.activeMountEl = null;
    }
    this.activeWeekIndex = null;
  }
}
