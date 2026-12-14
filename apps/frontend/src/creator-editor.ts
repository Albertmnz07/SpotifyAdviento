import type { ApiError, CreatorTrack, PublishCalendarResponse } from "./contracts/api.js";
import {
  DEFAULT_CALENDAR_TITLE,
  DEFAULT_TIMEZONE,
  MAX_CALENDAR_TITLE_CHARS,
  buildPublishRequest,
  clearDraftStorage,
  createDefaultDraft,
  evaluateDraftReadiness,
  loadDraftFromStorage,
  saveDraftToStorage,
  type CreatorDraft,
} from "./creator-draft.js";
import { createElement } from "./dom.js";
import { createTrackSearch } from "./track-search.js";
import {
  WEEKDAY_LABELS,
  buildWeekStripRows,
  formatIsoDateRange,
  parseIsoDate,
  type ParsedCalendarDate,
  type WeekStripPosition,
} from "./week-strips.js";

const FALLBACK_TIMEZONES = [
  "Europe/Madrid",
  "UTC",
  "Europe/London",
  "Europe/Paris",
  "Europe/Berlin",
  "America/New_York",
  "America/Chicago",
  "America/Denver",
  "America/Los_Angeles",
  "America/Mexico_City",
  "America/Sao_Paulo",
  "Asia/Tokyo",
  "Asia/Seoul",
  "Australia/Sydney",
] as const;

function getSupportedTimezones(): string[] {
  const intlWithSupported = Intl as typeof Intl & {
    supportedValuesOf?: (key: string) => string[];
  };
  if (typeof intlWithSupported.supportedValuesOf === "function") {
    try {
      const zones = intlWithSupported.supportedValuesOf("timeZone");
      if (zones.length > 0) {
        return zones.includes(DEFAULT_TIMEZONE) ? zones : [DEFAULT_TIMEZONE, ...zones];
      }
    } catch {
      // Fall back to curated IANA list below.
    }
  }
  return [...FALLBACK_TIMEZONES];
}

type PublishResult =
  | { ok: true; value: PublishCalendarResponse }
  | { ok: false; status: number; message: string };

async function publishCalendar(draft: CreatorDraft): Promise<PublishResult> {
  const payload = buildPublishRequest(draft);
  if (!payload) {
    return {
      ok: false,
      status: 0,
      message: "Assign a Track to every Calendar Day before publishing.",
    };
  }

  try {
    const response = await fetch("/api/creator/calendars", {
      method: "POST",
      credentials: "same-origin",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
      },
      body: JSON.stringify(payload),
    });

    if (response.ok) {
      return { ok: true, value: (await response.json()) as PublishCalendarResponse };
    }

    let apiError: ApiError | null = null;
    try {
      apiError = (await response.json()) as ApiError;
    } catch {
      apiError = null;
    }

    if (response.status === 401 || apiError?.code === "UNAUTHORIZED") {
      return {
        ok: false,
        status: 401,
        message: "Your Creator session expired. Please sign in again.",
      };
    }

    if (response.status === 429 || apiError?.code === "RATE_LIMITED") {
      const retryAfter = response.headers.get("Retry-After");
      const suffix = retryAfter ? ` Try again in ${retryAfter}s.` : " Please wait a moment.";
      return {
        ok: false,
        status: 429,
        message: `Spotify is rate limiting requests.${suffix}`,
      };
    }

    if (response.status === 502 || apiError?.code === "SPOTIFY_UPSTREAM_ERROR") {
      return {
        ok: false,
        status: 502,
        message:
          "Spotify is temporarily unavailable. Your draft is saved locally — please try again.",
      };
    }

    return {
      ok: false,
      status: response.status,
      message:
        apiError?.message ??
        "Could not publish this Calendar right now. Your draft is saved locally.",
    };
  } catch {
    return {
      ok: false,
      status: 0,
      message: "Could not reach the server. Your draft is saved locally — please try again.",
    };
  }
}

export interface CreatorEditorCallbacks {
  onLogout: () => Promise<boolean>;
  onUnauthorized: () => void;
}

function bindLogoutButton(
  logoutButton: HTMLButtonElement,
  onLogout: () => Promise<boolean>,
  setError: (message: string | null) => void,
): void {
  logoutButton.addEventListener("click", () => {
    logoutButton.disabled = true;
    logoutButton.textContent = "Logging out...";
    setError(null);

    void onLogout().then((ok) => {
      if (!ok) {
        logoutButton.disabled = false;
        logoutButton.textContent = "Log out";
        setError("Could not log out right now. Please try again.");
      }
    });
  });
}

function renderPublishedSuccess(
  container: HTMLElement,
  published: PublishCalendarResponse,
  effectiveTitle: string,
  callbacks: CreatorEditorCallbacks,
): void {
  const fullShareUrl = `${window.location.origin}${published.share_path}`;

  const card = createElement("section", "shell-card publish-success-card");

  const headerRow = createElement("div", "workspace-header");
  const headingGroup = createElement("div", "workspace-heading");
  headingGroup.append(
    createElement("p", "shell-kicker", "Calendar Published"),
    createElement("h1", "shell-title", effectiveTitle),
  );
  const logoutButton = createElement("button", "btn-secondary", "Log out");
  logoutButton.type = "button";
  headerRow.append(headingGroup, logoutButton);

  const description = createElement(
    "p",
    "shell-description",
    "Your Calendar is now live and immutable. Share this link so anyone can open and discover Tracks day by day without logging in.",
  );

  const shareRow = createElement("div", "share-link-row");
  const shareInput = createElement("input", "auth-input share-link-input");
  shareInput.type = "text";
  shareInput.readOnly = true;
  shareInput.value = fullShareUrl;
  shareInput.setAttribute("aria-label", "Published Share Link");

  const copyButton = createElement("button", "btn-primary", "Copy Share Link");
  copyButton.type = "button";
  shareRow.append(shareInput, copyButton);

  const copyStatus = createElement("p", "shell-meta");
  copyStatus.setAttribute("aria-live", "polite");

  const actionsRow = createElement("div", "publish-success-actions");
  const openLink = createElement("a", "btn-secondary share-open-link", "Open Calendar");
  openLink.href = published.share_path;
  openLink.target = "_blank";
  openLink.rel = "noopener noreferrer";

  const createAnotherButton = createElement("button", "btn-primary", "Create another Calendar");
  createAnotherButton.type = "button";
  actionsRow.append(openLink, createAnotherButton);

  const errorBanner = createElement("p", "auth-error");
  errorBanner.setAttribute("role", "alert");
  errorBanner.hidden = true;

  card.append(headerRow, description, shareRow, copyStatus, actionsRow, errorBanner);
  container.replaceChildren(card);

  copyButton.addEventListener("click", () => {
    const confirmCopied = (): void => {
      copyStatus.textContent = "Share Link copied to clipboard.";
      copyButton.textContent = "Copied!";
      window.setTimeout(() => {
        copyButton.textContent = "Copy Share Link";
      }, 2000);
    };

    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      void navigator.clipboard
        .writeText(fullShareUrl)
        .then(confirmCopied)
        .catch(() => {
          shareInput.select();
          copyStatus.textContent = "Select and copy the Share Link above.";
        });
    } else {
      shareInput.select();
      copyStatus.textContent = "Select and copy the Share Link above.";
    }
  });

  createAnotherButton.addEventListener("click", () => {
    renderCreatorEditor(container, callbacks);
  });

  bindLogoutButton(logoutButton, callbacks.onLogout, (message) => {
    if (!message) {
      errorBanner.hidden = true;
      errorBanner.textContent = "";
    } else {
      errorBanner.textContent = message;
      errorBanner.hidden = false;
    }
  });
}

export function renderCreatorEditor(
  container: HTMLElement,
  callbacks: CreatorEditorCallbacks,
): void {
  let draft: CreatorDraft = loadDraftFromStorage() ?? createDefaultDraft();
  let activeDate: string | null = null;
  let isPublishing = false;

  const workspace = createElement("section", "creator-workspace");

  // Header
  const header = createElement("header", "cal-header");
  const titleGroup = createElement("div");
  titleGroup.append(
    createElement("p", "shell-kicker", "Creator Workspace"),
    createElement("h1", "cal-title", "Curate a Musical Advent Calendar"),
  );
  const subtitle = createElement("div", "cal-subtitle");
  const rangeSummaryEl = createElement("span", "cal-date-range");
  const progressPillEl = createElement("span", "pill");
  const duplicatePillEl = createElement("span", "pill warning");
  duplicatePillEl.hidden = true;
  subtitle.append(rangeSummaryEl, progressPillEl, duplicatePillEl);
  titleGroup.append(subtitle);

  const headerActions = createElement("div", "creator-header-actions");
  const resetButton = createElement("button", "btn-secondary", "Reset draft");
  resetButton.type = "button";
  const publishButton = createElement("button", "btn-primary", "Publish Calendar");
  publishButton.type = "button";
  const logoutButton = createElement("button", "btn-secondary", "Log out");
  logoutButton.type = "button";
  headerActions.append(resetButton, publishButton, logoutButton);

  header.append(titleGroup, headerActions);
  workspace.append(header);

  // Settings panel
  const settingsPanel = createElement("section", "creator-settings-panel");
  settingsPanel.setAttribute("aria-label", "Calendar settings");

  const configGrid = createElement("div", "creator-config-grid");

  // Title field
  const titleField = createElement("div", "auth-field");
  const titleLabel = createElement("label", "auth-label", "Calendar title (optional)");
  titleLabel.htmlFor = "creator-calendar-title";
  const titleInput = createElement("input", "auth-input");
  titleInput.id = "creator-calendar-title";
  titleInput.type = "text";
  titleInput.value = draft.title;
  titleInput.placeholder = DEFAULT_CALENDAR_TITLE;
  const titleHint = createElement(
    "span",
    "field-hint",
    `Up to ${MAX_CALENDAR_TITLE_CHARS} characters. Blank defaults to "${DEFAULT_CALENDAR_TITLE}".`,
  );
  titleField.append(titleLabel, titleInput, titleHint);

  // Start Date field
  const startField = createElement("div", "auth-field");
  const startLabel = createElement("label", "auth-label", "Start date");
  startLabel.htmlFor = "creator-start-date";
  const startInput = createElement("input", "auth-input");
  startInput.id = "creator-start-date";
  startInput.type = "date";
  startInput.value = draft.startDate;
  startField.append(startLabel, startInput);

  // End Date field
  const endField = createElement("div", "auth-field");
  const endLabel = createElement("label", "auth-label", "End date");
  endLabel.htmlFor = "creator-end-date";
  const endInput = createElement("input", "auth-input");
  endInput.id = "creator-end-date";
  endInput.type = "date";
  endInput.value = draft.endDate;
  endField.append(endLabel, endInput);

  // Timezone field
  const tzField = createElement("div", "auth-field");
  const tzLabel = createElement("label", "auth-label", "Unlock time zone (IANA)");
  tzLabel.htmlFor = "creator-timezone";
  const tzSelect = createElement("select", "auth-input");
  tzSelect.id = "creator-timezone";
  const supportedZones = getSupportedTimezones();
  if (draft.timezone && !supportedZones.includes(draft.timezone)) {
    supportedZones.unshift(draft.timezone);
  }
  for (const zone of supportedZones) {
    const option = createElement("option", undefined, zone);
    option.value = zone;
    tzSelect.append(option);
  }
  tzSelect.value = draft.timezone || DEFAULT_TIMEZONE;
  tzField.append(tzLabel, tzSelect);

  configGrid.append(titleField, startField, endField, tzField);
  settingsPanel.append(configGrid);

  const settingsErrorEl = createElement("p", "auth-error");
  settingsErrorEl.setAttribute("role", "alert");
  settingsErrorEl.hidden = true;
  settingsPanel.append(settingsErrorEl);

  const autosaveNote = createElement(
    "p",
    "shell-meta creator-autosave-note",
    "Draft autosaves locally in your browser. Click any Calendar Day below to assign a Track.",
  );
  settingsPanel.append(autosaveNote);
  workspace.append(settingsPanel);

  // Publish / server error banner
  const publishErrorEl = createElement("p", "calendar-inline-notice");
  publishErrorEl.setAttribute("role", "alert");
  publishErrorEl.hidden = true;
  workspace.append(publishErrorEl);

  const setPublishError = (message: string | null): void => {
    if (!message) {
      publishErrorEl.hidden = true;
      publishErrorEl.textContent = "";
    } else {
      publishErrorEl.hidden = false;
      publishErrorEl.textContent = message;
    }
  };

  // Timeline mount
  const timelineMount = createElement("div", "timeline-scroll");
  workspace.append(timelineMount);
  container.replaceChildren(workspace);

  const persistDraft = (): void => {
    saveDraftToStorage(draft);
  };

  const updateSummaryAndControls = () => {
    const readiness = evaluateDraftReadiness(draft);

    // Update header summary & controls
    if (readiness.range.ok) {
      rangeSummaryEl.textContent = formatIsoDateRange(draft.startDate, draft.endDate);
      progressPillEl.textContent = `${readiness.assignedCount} / ${readiness.totalCount} assigned`;
      progressPillEl.className =
        readiness.assignedCount === readiness.totalCount && readiness.totalCount > 0
          ? "pill green"
          : "pill";
    } else {
      rangeSummaryEl.textContent = "Invalid date range";
      progressPillEl.textContent = "0 / 0 assigned";
      progressPillEl.className = "pill";
    }

    if (readiness.duplicateDates.size > 0) {
      duplicatePillEl.hidden = false;
      duplicatePillEl.textContent = `Duplicate Track on ${readiness.duplicateDates.size} days (publishing allowed)`;
    } else {
      duplicatePillEl.hidden = true;
      duplicatePillEl.textContent = "";
    }

    const validationErrors: string[] = [];
    if (readiness.titleError) {
      validationErrors.push(readiness.titleError);
    }
    if (!readiness.range.ok) {
      validationErrors.push(readiness.range.error);
    }
    if (readiness.timezoneError) {
      validationErrors.push(readiness.timezoneError);
    }

    if (validationErrors.length > 0) {
      settingsErrorEl.textContent = validationErrors.join(" ");
      settingsErrorEl.hidden = false;
    } else {
      settingsErrorEl.hidden = true;
      settingsErrorEl.textContent = "";
    }

    publishButton.disabled = isPublishing || !readiness.canPublish;
    publishButton.textContent = isPublishing ? "Publishing..." : "Publish Calendar";

    return readiness;
  };

  const renderTimeline = (options: { focusDrawer?: boolean } = {}): void => {
    const { focusDrawer = false } = options;
    const readiness = updateSummaryAndControls();

    if (!readiness.range.ok) {
      activeDate = null;
      timelineMount.replaceChildren(
        createElement(
          "p",
          "loading-state",
          "Adjust the start and end dates to edit Calendar Days.",
        ),
      );
      return;
    }

    if (activeDate && !readiness.range.dates.includes(activeDate)) {
      activeDate = null;
    }

    const timeline = createElement("div", "week-strips-timeline");

    const headerRow = createElement("div", "week-strip-header-row");
    headerRow.append(createElement("div", "week-strip-header-gutter", "Month"));
    for (const weekday of WEEKDAY_LABELS) {
      headerRow.append(createElement("div", "week-strip-header-weekday", weekday));
    }
    timeline.append(headerRow);

    const parsedDays: ParsedCalendarDate[] = readiness.range.dates.map(parseIsoDate);
    const rows = buildWeekStripRows(parsedDays);

    for (const row of rows) {
      const weekWrap = createElement("div", "week-strip-week-wrap");
      const weekRow = createElement("div", "week-strip-week-row");

      const gutter = createElement(
        "div",
        row.isCrossMonth ? "week-strip-gutter cross-month" : "week-strip-gutter",
      );
      if (row.isCrossMonth) {
        gutter.append(
          createElement("span", undefined, row.monthsInWeek[0] ?? ""),
          createElement("span", "week-strip-gutter-arrow", "↓"),
          createElement("span", undefined, row.monthsInWeek[1] ?? ""),
        );
      } else {
        gutter.textContent = row.monthsInWeek[0] ?? "";
      }
      weekRow.append(gutter);

      let activeDateInThisWeek: string | null = null;

      for (const position of row.positions) {
        if (!position) {
          const placeholder = createElement("div", "calendar-day out-of-range");
          placeholder.setAttribute("aria-hidden", "true");
          weekRow.append(placeholder);
          continue;
        }

        const date = position.item.iso;
        const assigned = draft.assignments[date];
        const isEditing = activeDate === date;
        const isDuplicate = readiness.duplicateDates.has(date);

        if (isEditing) {
          activeDateInThisWeek = date;
        }

        const dayEl = createCalendarDayElement(position, assigned, isEditing, isDuplicate);
        const activateDay = (): void => {
          setPublishError(null);
          const opening = activeDate !== date;
          activeDate = opening ? date : null;
          renderTimeline({ focusDrawer: opening });
        };

        dayEl.addEventListener("click", activateDay);
        dayEl.addEventListener("keydown", (event) => {
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            activateDay();
          }
        });

        weekRow.append(dayEl);
      }

      weekWrap.append(weekRow);

      if (activeDateInThisWeek) {
        const selectedDate = activeDateInThisWeek;
        const drawer = createInlinePickerDrawer(
          selectedDate,
          draft.assignments[selectedDate],
          readiness.duplicateDates.has(selectedDate),
          {
            onUnauthorized: callbacks.onUnauthorized,
            onAssign: (track) => {
              draft.assignments[selectedDate] = track;
              persistDraft();
              activeDate = null;
              setPublishError(null);
              renderTimeline();
            },
            onClear: () => {
              delete draft.assignments[selectedDate];
              persistDraft();
              setPublishError(null);
              renderTimeline();
            },
            onClose: () => {
              activeDate = null;
              renderTimeline();
            },
          },
        );
        weekWrap.append(drawer.element);
        if (focusDrawer) {
          drawer.focusInput();
        }
      }

      timeline.append(weekWrap);
    }

    timelineMount.replaceChildren(timeline);
  };

  const applySettingsChange = (update: () => void, rerenderTimeline: boolean): void => {
    update();
    persistDraft();
    setPublishError(null);
    if (rerenderTimeline) {
      renderTimeline({ focusDrawer: false });
    } else {
      updateSummaryAndControls();
    }
  };

  titleInput.addEventListener("input", () => {
    applySettingsChange(() => {
      draft.title = titleInput.value;
    }, false);
  });

  startInput.addEventListener("change", () => {
    applySettingsChange(() => {
      draft.startDate = startInput.value;
    }, true);
  });

  endInput.addEventListener("change", () => {
    applySettingsChange(() => {
      draft.endDate = endInput.value;
    }, true);
  });

  tzSelect.addEventListener("change", () => {
    applySettingsChange(() => {
      draft.timezone = tzSelect.value;
    }, false);
  });

  resetButton.addEventListener("click", () => {
    clearDraftStorage();
    draft = createDefaultDraft();
    activeDate = null;
    titleInput.value = draft.title;
    startInput.value = draft.startDate;
    endInput.value = draft.endDate;
    tzSelect.value = draft.timezone;
    setPublishError(null);
    renderTimeline();
  });

  publishButton.addEventListener("click", () => {
    if (isPublishing) {
      return;
    }
    const readiness = evaluateDraftReadiness(draft);
    if (!readiness.canPublish) {
      return;
    }

    isPublishing = true;
    setPublishError(null);
    updateSummaryAndControls();

    void publishCalendar(draft).then((result) => {
      isPublishing = false;
      if (result.ok) {
        clearDraftStorage();
        renderPublishedSuccess(container, result.value, readiness.effectiveTitle, callbacks);
        return;
      }

      if (result.status === 401) {
        callbacks.onUnauthorized();
        return;
      }

      setPublishError(result.message);
      updateSummaryAndControls();
    });
  });

  bindLogoutButton(logoutButton, callbacks.onLogout, setPublishError);

  renderTimeline();
}

function createCalendarDayElement(
  position: WeekStripPosition<ParsedCalendarDate>,
  assigned: CreatorTrack | undefined,
  isEditing: boolean,
  isDuplicate: boolean,
): HTMLElement {
  const { item, isSeamLeft, showMonthTag, monthAccentIndex } = position;
  const dayEl = createElement("article", "calendar-day is-interactive");
  dayEl.dataset["date"] = item.iso;
  dayEl.setAttribute("role", "button");
  dayEl.tabIndex = 0;
  dayEl.setAttribute("aria-pressed", isEditing ? "true" : "false");
  dayEl.classList.add(monthAccentIndex === 0 ? "month-accent-a" : "month-accent-b");
  dayEl.classList.add(assigned ? "state-assigned" : "state-unassigned");

  if (isSeamLeft) {
    dayEl.classList.add("month-seam-left");
  }
  if (isEditing) {
    dayEl.classList.add("state-editing");
  }
  if (isDuplicate) {
    dayEl.classList.add("has-duplicate");
  }

  const topRow = createElement("div", "day-top");
  const leftMeta = createElement("div", "day-top-left");
  leftMeta.append(createElement("span", "day-num", String(item.day)));
  const weekdayLabel = WEEKDAY_LABELS[item.weekday];
  if (weekdayLabel) {
    leftMeta.append(createElement("span", "day-weekday", weekdayLabel));
  }
  if (showMonthTag) {
    leftMeta.append(
      createElement(
        "span",
        item.day === 1 ? "day-month-tag month-start" : "day-month-tag",
        item.monthShort,
      ),
    );
  }
  topRow.append(leftMeta);

  if (isDuplicate) {
    topRow.append(createElement("span", "duplicate-badge", "Duplicate"));
  } else if (assigned) {
    topRow.append(createElement("span", "assigned-badge", "Assigned"));
  }
  dayEl.append(topRow);

  if (!assigned) {
    const emptyBody = createElement("div", "day-state-body");
    emptyBody.append(
      createElement(
        "span",
        "unassigned-indicator",
        isEditing ? "Picking Track..." : "No Track yet",
      ),
      createElement("span", "day-hint", "Click to assign a Track"),
    );
    dayEl.append(emptyBody);
    return dayEl;
  }

  const trackRow = createElement("div", "track-mini");
  const coverImg = createElement("img", "cover-art");
  coverImg.src = assigned.cover_url;
  coverImg.alt = `${assigned.title} cover artwork`;
  coverImg.loading = "lazy";
  coverImg.referrerPolicy = "no-referrer";

  const trackMeta = createElement("div", "track-meta");
  const titleEl = createElement("div", "track-title", assigned.title);
  titleEl.title = assigned.title;
  const artistEl = createElement("div", "track-artist", assigned.artist);
  artistEl.title = assigned.artist;
  trackMeta.append(titleEl, artistEl);

  trackRow.append(coverImg, trackMeta);
  dayEl.append(trackRow);

  const footer = createElement("div", "status-footer");
  footer.append(
    createElement(
      "span",
      "day-hint",
      isEditing ? "Editing selection" : "Click to replace or clear",
    ),
  );
  dayEl.append(footer);

  return dayEl;
}

function createInlinePickerDrawer(
  date: string,
  assigned: CreatorTrack | undefined,
  isDuplicate: boolean,
  actions: {
    onUnauthorized: () => void;
    onAssign: (track: CreatorTrack) => void;
    onClear: () => void;
    onClose: () => void;
  },
): { element: HTMLElement; focusInput: () => void } {
  const drawer = createElement("section", "inline-player-drawer inline-picker-drawer");
  drawer.setAttribute("aria-label", `Assign Track for ${date}`);

  const header = createElement("div", "inline-drawer-header");
  const heading = createElement("div", "inline-drawer-meta");
  heading.append(
    createElement("div", "inline-drawer-date", formatIsoDateRange(date, date)),
    createElement(
      "div",
      "inline-drawer-title",
      assigned ? `Current Track: ${assigned.title} — ${assigned.artist}` : "Choose a Spotify Track",
    ),
  );
  if (isDuplicate) {
    heading.append(
      createElement(
        "div",
        "inline-drawer-unavailable",
        "Note: this Track is also assigned to another Calendar Day (publishing is still allowed).",
      ),
    );
  }

  const actionRow = createElement("div", "inline-drawer-actions");
  if (assigned) {
    const clearButton = createElement("button", "btn-secondary drawer-clear-button", "Clear Track");
    clearButton.type = "button";
    clearButton.addEventListener("click", actions.onClear);
    actionRow.append(clearButton);
  }

  const closeButton = createElement("button", "inline-drawer-close", "Close");
  closeButton.type = "button";
  closeButton.addEventListener("click", actions.onClose);
  actionRow.append(closeButton);

  header.append(heading, actionRow);

  const trackSearch = createTrackSearch({
    onUnauthorized: actions.onUnauthorized,
    onSelectTrack: actions.onAssign,
  });

  drawer.append(header, trackSearch.element);

  return {
    element: drawer,
    focusInput: () => {
      trackSearch.focusInput();
    },
  };
}
