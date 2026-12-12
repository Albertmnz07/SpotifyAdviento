/* eslint-disable */
// This file is auto-generated from apps/contracts/api.schema.json.
// Do not edit directly; run `mise run contracts:generate` instead.

/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "CalendarDay".
 */
export type CalendarDay = LockedCalendarDay | AvailableCalendarDay | DiscoveredCalendarDay;
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "ApiErrorCode".
 */
export type ApiErrorCode =
  | "INVALID_REQUEST"
  | "UNAUTHORIZED"
  | "CALENDAR_DAY_LOCKED"
  | "NOT_FOUND"
  | "VALIDATION_FAILED"
  | "TRACK_UNRESOLVABLE"
  | "RATE_LIMITED"
  | "SPOTIFY_UPSTREAM_ERROR"
  | "SERVICE_UNAVAILABLE"
  | "INTERNAL_ERROR";

export interface SpotifyAdventApi {}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "CreatorSessionLoginRequest".
 */
export interface CreatorSessionLoginRequest {
  secret: string;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "CreatorSessionResponse".
 */
export interface CreatorSessionResponse {
  authenticated: boolean;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "CreatorTrack".
 */
export interface CreatorTrack {
  spotify_track_id: string;
  title: string;
  artist: string;
  album: string;
  cover_url: string;
  spotify_uri: string;
  spotify_url: string;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "CreatorTrackSearchResponse".
 */
export interface CreatorTrackSearchResponse {
  /**
   * @maxItems 10
   */
  tracks: CreatorTrack[];
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "PublishCalendarDayInput".
 */
export interface PublishCalendarDayInput {
  date: string;
  spotify_track_id: string;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "PublishCalendarRequest".
 */
export interface PublishCalendarRequest {
  title?: string | null;
  timezone?: string;
  start_date: string;
  end_date: string;
  /**
   * @minItems 1
   * @maxItems 31
   */
  days: PublishCalendarDayInput[];
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "PublishCalendarResponse".
 */
export interface PublishCalendarResponse {
  share_token: string;
  share_path: string;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "Track".
 */
export interface Track {
  spotify_track_id: string;
  title: string;
  artist: string;
  cover_url: string;
  is_available: boolean;
  spotify_uri: string;
  spotify_url: string;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "LockedCalendarDay".
 */
export interface LockedCalendarDay {
  date: string;
  state: "locked";
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "AvailableCalendarDay".
 */
export interface AvailableCalendarDay {
  date: string;
  state: "available";
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "DiscoveredCalendarDay".
 */
export interface DiscoveredCalendarDay {
  date: string;
  state: "discovered";
  track: Track;
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "CalendarResponse".
 */
export interface CalendarResponse {
  title: string;
  timezone: string;
  start_date: string;
  end_date: string;
  current_date: string;
  /**
   * @minItems 1
   * @maxItems 31
   */
  days: CalendarDay[];
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "HealthResponse".
 */
export interface HealthResponse {
  status: "ok";
}
/**
 * This interface was referenced by `SpotifyAdventApi`'s JSON-Schema
 * via the `definition` "ApiError".
 */
export interface ApiError {
  code: ApiErrorCode;
  message: string;
}
