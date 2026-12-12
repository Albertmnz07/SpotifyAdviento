import type { CreatorTrack, PublishCalendarRequest } from "./contracts/api.js";

export const DEFAULT_CALENDAR_TITLE = "Spotify Advent";
export const DEFAULT_TIMEZONE = "Europe/Madrid";
export const MAX_CALENDAR_TITLE_CHARS = 80;
export const MAX_CALENDAR_DAYS = 31;
export const CREATOR_DRAFT_STORAGE_KEY = "spotify_advent_creator_draft_v1";

export interface CreatorDraft {
  title: string;
  timezone: string;
  startDate: string;
  endDate: string;
  assignments: Record<string, CreatorTrack>;
}

export type DateRangeResult = { ok: true; dates: string[] } | { ok: false; error: string };

export interface DraftReadiness {
  range: DateRangeResult;
  effectiveTitle: string;
  titleError: string | null;
  timezoneError: string | null;
  assignedCount: number;
  totalCount: number;
  duplicateDates: Set<string>;
  canPublish: boolean;
}

const ISO_DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const MS_PER_DAY = 24 * 60 * 60 * 1000;

function parseStrictUtcDate(iso: string): Date | null {
  if (!ISO_DATE_RE.test(iso)) {
    return null;
  }
  const parts = iso.split("-");
  const year = Number(parts[0]);
  const month = Number(parts[1]);
  const day = Number(parts[2]);
  const date = new Date(Date.UTC(year, month - 1, day));
  if (
    date.getUTCFullYear() !== year ||
    date.getUTCMonth() !== month - 1 ||
    date.getUTCDate() !== day
  ) {
    return null;
  }
  return date;
}

function formatUtcIsoDate(date: Date): string {
  const year = String(date.getUTCFullYear()).padStart(4, "0");
  const month = String(date.getUTCMonth() + 1).padStart(2, "0");
  const day = String(date.getUTCDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

export function enumerateDateRange(startIso: string, endIso: string): DateRangeResult {
  const start = parseStrictUtcDate(startIso);
  if (!start) {
    return { ok: false, error: "Choose a valid start date." };
  }
  const end = parseStrictUtcDate(endIso);
  if (!end) {
    return { ok: false, error: "Choose a valid end date." };
  }
  const diffDays = Math.round((end.getTime() - start.getTime()) / MS_PER_DAY);
  if (diffDays < 0) {
    return { ok: false, error: "End date must be on or after the start date." };
  }
  const totalDays = diffDays + 1;
  if (totalDays > MAX_CALENDAR_DAYS) {
    return {
      ok: false,
      error: `Calendar range can span at most ${MAX_CALENDAR_DAYS} contiguous days (currently ${totalDays}).`,
    };
  }

  const dates: string[] = [];
  for (let offset = 0; offset < totalDays; offset += 1) {
    dates.push(formatUtcIsoDate(new Date(start.getTime() + offset * MS_PER_DAY)));
  }
  return { ok: true, dates };
}

export function findDuplicateTrackDates(
  dates: readonly string[],
  assignments: Record<string, CreatorTrack>,
): Set<string> {
  const datesByTrackId = new Map<string, string[]>();
  for (const date of dates) {
    const track = assignments[date];
    if (!track) {
      continue;
    }
    const existing = datesByTrackId.get(track.spotify_track_id);
    if (existing) {
      existing.push(date);
    } else {
      datesByTrackId.set(track.spotify_track_id, [date]);
    }
  }

  const duplicates = new Set<string>();
  for (const matchedDates of datesByTrackId.values()) {
    if (matchedDates.length > 1) {
      for (const date of matchedDates) {
        duplicates.add(date);
      }
    }
  }
  return duplicates;
}

export function evaluateDraftReadiness(draft: CreatorDraft): DraftReadiness {
  const trimmedTitle = draft.title.trim();
  const titleChars = Array.from(trimmedTitle).length;
  const titleError =
    titleChars > MAX_CALENDAR_TITLE_CHARS
      ? `Title must be ${MAX_CALENDAR_TITLE_CHARS} characters or fewer (currently ${titleChars}).`
      : null;
  const effectiveTitle = trimmedTitle.length > 0 ? trimmedTitle : DEFAULT_CALENDAR_TITLE;

  const timezoneError = draft.timezone.trim().length === 0 ? "Choose an IANA time zone." : null;
  const range = enumerateDateRange(draft.startDate, draft.endDate);

  if (!range.ok) {
    return {
      range,
      effectiveTitle,
      titleError,
      timezoneError,
      assignedCount: 0,
      totalCount: 0,
      duplicateDates: new Set<string>(),
      canPublish: false,
    };
  }

  let assignedCount = 0;
  for (const date of range.dates) {
    if (draft.assignments[date]) {
      assignedCount += 1;
    }
  }
  const totalCount = range.dates.length;
  const duplicateDates = findDuplicateTrackDates(range.dates, draft.assignments);
  const canPublish =
    titleError === null && timezoneError === null && totalCount > 0 && assignedCount === totalCount;

  return {
    range,
    effectiveTitle,
    titleError,
    timezoneError,
    assignedCount,
    totalCount,
    duplicateDates,
    canPublish,
  };
}

export function buildPublishRequest(draft: CreatorDraft): PublishCalendarRequest | null {
  const readiness = evaluateDraftReadiness(draft);
  if (!readiness.canPublish || !readiness.range.ok) {
    return null;
  }

  const days = readiness.range.dates.map((date) => {
    const track = draft.assignments[date];
    if (!track) {
      throw new Error(`Missing Track assignment for ${date}`);
    }
    return {
      date,
      spotify_track_id: track.spotify_track_id,
    };
  });

  const trimmedTitle = draft.title.trim();
  const request: PublishCalendarRequest = {
    timezone: draft.timezone.trim(),
    start_date: draft.startDate,
    end_date: draft.endDate,
    days,
  };
  if (trimmedTitle.length > 0) {
    request.title = trimmedTitle;
  }
  return request;
}

export function createDefaultDraft(today: Date = new Date()): CreatorDraft {
  const startUtc = new Date(Date.UTC(today.getFullYear(), today.getMonth(), today.getDate()));
  const endUtc = new Date(startUtc.getTime() + 6 * MS_PER_DAY);
  return {
    title: "",
    timezone: DEFAULT_TIMEZONE,
    startDate: formatUtcIsoDate(startUtc),
    endDate: formatUtcIsoDate(endUtc),
    assignments: {},
  };
}

function isCreatorTrack(value: unknown): value is CreatorTrack {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate["spotify_track_id"] === "string" &&
    typeof candidate["title"] === "string" &&
    typeof candidate["artist"] === "string" &&
    typeof candidate["album"] === "string" &&
    typeof candidate["cover_url"] === "string" &&
    typeof candidate["spotify_uri"] === "string" &&
    typeof candidate["spotify_url"] === "string"
  );
}

export function serializeDraft(draft: CreatorDraft): string {
  return JSON.stringify(draft);
}

export function parseStoredDraft(raw: string | null): CreatorDraft | null {
  if (!raw) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) {
      return null;
    }
    const obj = parsed as Record<string, unknown>;
    if (
      typeof obj["title"] !== "string" ||
      typeof obj["timezone"] !== "string" ||
      typeof obj["startDate"] !== "string" ||
      typeof obj["endDate"] !== "string" ||
      typeof obj["assignments"] !== "object" ||
      obj["assignments"] === null
    ) {
      return null;
    }

    const rawAssignments = obj["assignments"] as Record<string, unknown>;
    const assignments: Record<string, CreatorTrack> = {};
    for (const [date, track] of Object.entries(rawAssignments)) {
      if (ISO_DATE_RE.test(date) && isCreatorTrack(track)) {
        assignments[date] = track;
      }
    }

    return {
      title: obj["title"],
      timezone: obj["timezone"],
      startDate: obj["startDate"],
      endDate: obj["endDate"],
      assignments,
    };
  } catch {
    return null;
  }
}

export function loadDraftFromStorage(): CreatorDraft | null {
  try {
    return parseStoredDraft(window.localStorage.getItem(CREATOR_DRAFT_STORAGE_KEY));
  } catch {
    return null;
  }
}

export function saveDraftToStorage(draft: CreatorDraft): void {
  try {
    window.localStorage.setItem(CREATOR_DRAFT_STORAGE_KEY, serializeDraft(draft));
  } catch {
    // Ignore storage quota or private-mode restrictions.
  }
}

export function clearDraftStorage(): void {
  try {
    window.localStorage.removeItem(CREATOR_DRAFT_STORAGE_KEY);
  } catch {
    // Ignore storage errors.
  }
}
