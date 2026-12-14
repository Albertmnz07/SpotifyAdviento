import type {
  ApiError,
  CalendarDay,
  CalendarResponse,
  DiscoveredCalendarDay,
} from "./contracts/api.js";
import { createElement } from "./dom.js";
import {
  INITIAL_PLAYBACK_SLICE,
  SpotifyEmbedManager,
  onPlaybackUpdate,
  resolveDiscoveredDayActivation,
  type DiscoveredDayActivation,
  type PlaybackSlice,
  type PlaybackUpdateEvent,
} from "./playback.js";
import {
  WEEKDAY_LABELS,
  buildWeekStripRows,
  formatIsoDateRange,
  parseIsoDate,
  type ParsedCalendarDate,
  type WeekStripPosition,
} from "./week-strips.js";

interface TimelineCalendarDay extends ParsedCalendarDate {
  calendarDay: CalendarDay;
}

interface MountedDrawer {
  weekIndex: number;
  drawerEl: HTMLElement;
  dateEl: HTMLElement;
  coverEl: HTMLImageElement;
  titleEl: HTMLElement;
  artistEl: HTMLElement;
  unavailableEl: HTMLElement;
  openLinkEl: HTMLAnchorElement;
  embedMountEl: HTMLElement;
}

function renderNotFound(container: HTMLElement): void {
  document.title = "Calendar Not Found — Musical Advent Calendar";
  const card = createElement("section", "shell-card status-panel");
  card.append(
    createElement("p", "shell-kicker", "404 Not Found"),
    createElement("h1", "shell-title", "Calendar not found"),
    createElement(
      "p",
      "shell-description",
      "This Share Link does not match a published Calendar. Double-check the link with the person who shared it.",
    ),
  );
  container.replaceChildren(card);
}

function renderLoadError(container: HTMLElement, message: string, onRetry: () => void): void {
  document.title = "Unable to Load Calendar — Musical Advent Calendar";
  const card = createElement("section", "shell-card status-panel");
  const retryButton = createElement("button", "retry-button", "Try again");
  retryButton.type = "button";
  retryButton.addEventListener("click", onRetry);

  card.append(
    createElement("p", "shell-kicker", "Temporary Error"),
    createElement("h1", "shell-title", "Could not load this Calendar"),
    createElement("p", "shell-description", message),
    retryButton,
  );
  container.replaceChildren(card);
}

function populateCalendarDayElement(
  dayEl: HTMLElement,
  position: WeekStripPosition<TimelineCalendarDay>,
  calendarDay: CalendarDay,
  currentDate: string,
  isPlaying: boolean,
  isDiscovering: boolean,
): void {
  const { item, isSeamLeft, showMonthTag, monthAccentIndex } = position;
  const isToday = calendarDay.date === currentDate;

  dayEl.className = "calendar-day";
  dayEl.dataset["date"] = calendarDay.date;
  dayEl.dataset["state"] = isPlaying ? "playing" : calendarDay.state;
  dayEl.classList.add(monthAccentIndex === 0 ? "month-accent-a" : "month-accent-b");

  if (isSeamLeft) {
    dayEl.classList.add("month-seam-left");
  }

  dayEl.replaceChildren();

  const topRow = createElement("div", "day-top");
  const leftMeta = createElement("div", "day-top-left");
  leftMeta.append(createElement("span", "day-num", String(item.day)));
  const weekdayLabel = WEEKDAY_LABELS[item.weekday];
  if (weekdayLabel) {
    leftMeta.append(createElement("span", "day-weekday", weekdayLabel));
  }
  if (showMonthTag) {
    const monthTag = createElement(
      "span",
      item.day === 1 ? "day-month-tag month-start" : "day-month-tag",
      item.monthShort,
    );
    leftMeta.append(monthTag);
  }
  topRow.append(leftMeta);

  if (isPlaying) {
    topRow.append(createElement("span", "playing-badge", "Playing"));
  } else if (isToday) {
    topRow.append(createElement("span", "today-badge", "Today"));
  }
  dayEl.append(topRow);

  if (calendarDay.state === "locked") {
    dayEl.classList.add("state-locked");
    dayEl.removeAttribute("role");
    dayEl.removeAttribute("tabindex");
    dayEl.removeAttribute("aria-pressed");
    dayEl.setAttribute("aria-disabled", "true");
    const lockBody = createElement("div", "day-state-body");
    lockBody.append(
      createElement("span", "lock-indicator", "Locked"),
      createElement("span", "day-hint", "Unlocks on this date"),
    );
    dayEl.append(lockBody);
    return;
  }

  dayEl.setAttribute("role", "button");
  dayEl.tabIndex = 0;
  dayEl.removeAttribute("aria-disabled");

  if (calendarDay.state === "available") {
    dayEl.classList.add("state-available", "is-interactive");
    dayEl.setAttribute("aria-pressed", "false");
    const availBody = createElement("div", "day-state-body");
    availBody.append(
      createElement("span", "available-indicator", isDiscovering ? "Opening..." : "Ready to open"),
      createElement(
        "span",
        "day-hint",
        isDiscovering ? "Revealing Track..." : "Click to discover Track",
      ),
    );
    dayEl.append(availBody);
    return;
  }

  const { track } = calendarDay;
  dayEl.classList.add("state-discovered", "is-interactive");
  if (!track.is_available) {
    dayEl.classList.add("state-unavailable");
  }
  if (isPlaying) {
    dayEl.classList.add("state-playing");
  }
  dayEl.setAttribute("aria-pressed", isPlaying ? "true" : "false");

  const trackRow = createElement("div", "track-mini");
  const coverImg = createElement("img", "cover-art");
  coverImg.src = track.cover_url;
  coverImg.alt = `${track.title} cover artwork`;
  coverImg.loading = "lazy";

  const trackMeta = createElement("div", "track-meta");
  const titleEl = createElement("div", "track-title", track.title);
  titleEl.title = track.title;
  const artistEl = createElement("div", "track-artist", track.artist);
  artistEl.title = track.artist;
  trackMeta.append(titleEl, artistEl);

  trackRow.append(coverImg, trackMeta);
  dayEl.append(trackRow);

  const footer = createElement("div", "status-footer");
  const attributionGroup = createElement("span", "spotify-attribution-group");
  attributionGroup.append(createElement("span", "spotify-attribution", "Spotify"));
  if (!track.is_available) {
    attributionGroup.append(
      createElement("span", "spotify-attribution unavailable", "Unavailable"),
    );
  }
  footer.append(attributionGroup);

  const openLink = createElement("a", "open-spotify-link", "Open in Spotify");
  openLink.href = track.spotify_url;
  openLink.target = "_blank";
  openLink.rel = "noopener noreferrer";
  openLink.addEventListener("click", (event) => {
    event.stopPropagation();
  });
  footer.append(openLink);

  dayEl.append(footer);
}

function createInlineDrawer(weekIndex: number, onClose: () => void): MountedDrawer {
  const drawerEl = createElement("section", "inline-player-drawer");
  drawerEl.setAttribute("aria-label", "Inline Track player");

  const drawerHeader = createElement("div", "inline-drawer-header");
  const trackSummary = createElement("div", "inline-drawer-track");

  const coverEl = createElement("img", "inline-drawer-cover");
  coverEl.alt = "";

  const metaEl = createElement("div", "inline-drawer-meta");
  const dateEl = createElement("div", "inline-drawer-date");
  const titleEl = createElement("div", "inline-drawer-title");
  const artistEl = createElement("div", "inline-drawer-artist");
  const unavailableEl = createElement("div", "inline-drawer-unavailable");
  unavailableEl.hidden = true;
  metaEl.append(dateEl, titleEl, artistEl, unavailableEl);

  trackSummary.append(coverEl, metaEl);

  const actionsEl = createElement("div", "inline-drawer-actions");
  const openLinkEl = createElement("a", "inline-drawer-open-link", "Open in Spotify");
  openLinkEl.target = "_blank";
  openLinkEl.rel = "noopener noreferrer";

  const closeButton = createElement("button", "inline-drawer-close", "Close");
  closeButton.type = "button";
  closeButton.addEventListener("click", onClose);

  actionsEl.append(openLinkEl, closeButton);
  drawerHeader.append(trackSummary, actionsEl);

  const embedMountEl = createElement("div", "inline-drawer-embed");
  drawerEl.append(drawerHeader, embedMountEl);

  return {
    weekIndex,
    drawerEl,
    dateEl,
    coverEl,
    titleEl,
    artistEl,
    unavailableEl,
    openLinkEl,
    embedMountEl,
  };
}

function updateDrawerMetadata(
  drawer: MountedDrawer,
  discoveredDay: DiscoveredCalendarDay,
  activation: DiscoveredDayActivation,
): void {
  const { track } = discoveredDay;
  drawer.dateEl.textContent = formatIsoDateRange(discoveredDay.date, discoveredDay.date);
  drawer.coverEl.src = track.cover_url;
  drawer.coverEl.alt = `${track.title} cover artwork`;
  drawer.titleEl.textContent = track.title;
  drawer.artistEl.textContent = track.artist;
  drawer.openLinkEl.href = track.spotify_url;

  drawer.unavailableEl.hidden = activation.unavailableNotice === null;
  drawer.unavailableEl.textContent = activation.unavailableNotice ?? "";
  drawer.embedMountEl.hidden = activation.hideEmbedMount;
}

function renderCalendar(
  container: HTMLElement,
  shareLink: string,
  calendar: CalendarResponse,
): void {
  document.title = `${calendar.title} — Musical Advent Calendar`;

  const embedManager = new SpotifyEmbedManager();
  embedManager.preload();

  const daysByDate = new Map<string, CalendarDay>();
  for (const day of calendar.days) {
    daysByDate.set(day.date, day);
  }

  const totalCount = calendar.days.length;
  const countDiscovered = (): number => {
    let count = 0;
    for (const day of daysByDate.values()) {
      if (day.state === "discovered") {
        count += 1;
      }
    }
    return count;
  };

  let playback: PlaybackSlice = INITIAL_PLAYBACK_SLICE;
  let activeDrawer: MountedDrawer | null = null;
  const discoveringDates = new Set<string>();
  const dayBindings = new Map<
    string,
    { el: HTMLElement; position: WeekStripPosition<TimelineCalendarDay>; weekIndex: number }
  >();
  const weekWraps: HTMLElement[] = [];

  const wrapper = createElement("section", "visitor-calendar");

  const header = createElement("header", "cal-header");
  const titleGroup = createElement("div");
  titleGroup.append(createElement("h1", "cal-title", calendar.title));

  const discoveredCounterEl = createElement(
    "span",
    "pill green",
    `${countDiscovered()} / ${totalCount} discovered`,
  );

  const subtitle = createElement("div", "cal-subtitle");
  subtitle.append(
    createElement(
      "span",
      "cal-date-range",
      formatIsoDateRange(calendar.start_date, calendar.end_date),
    ),
    createElement("span", "pill", `Timezone: ${calendar.timezone}`),
    discoveredCounterEl,
  );
  titleGroup.append(subtitle);
  header.append(titleGroup);
  wrapper.append(header);

  const legend = createElement("div", "legend");
  const legendEntries: ReadonlyArray<readonly [string, string]> = [
    ["locked", "Locked"],
    ["available", "Available"],
    ["discovered", "Discovered"],
    ["playing", "Playing"],
  ];
  for (const [dotClass, label] of legendEntries) {
    const item = createElement("span", "legend-item");
    item.append(createElement("span", `dot ${dotClass}`), document.createTextNode(label));
    legend.append(item);
  }
  wrapper.append(legend);

  const inlineNoticeEl = createElement("p", "calendar-inline-notice");
  inlineNoticeEl.hidden = true;
  inlineNoticeEl.setAttribute("role", "alert");
  wrapper.append(inlineNoticeEl);

  const setInlineNotice = (message: string | null): void => {
    if (!message) {
      inlineNoticeEl.hidden = true;
      inlineNoticeEl.textContent = "";
    } else {
      inlineNoticeEl.hidden = false;
      inlineNoticeEl.textContent = message;
    }
  };

  const refreshDayElement = (date: string): void => {
    const binding = dayBindings.get(date);
    const day = daysByDate.get(date);
    if (!binding || !day) {
      return;
    }
    populateCalendarDayElement(
      binding.el,
      binding.position,
      day,
      calendar.current_date,
      playback.playingDate === date,
      discoveringDates.has(date),
    );
  };

  const setPlayback = (nextState: PlaybackSlice): void => {
    const previousPlayingDate = playback.playingDate;
    playback = nextState;
    if (previousPlayingDate === nextState.playingDate) {
      return;
    }
    if (previousPlayingDate) {
      refreshDayElement(previousPlayingDate);
    }
    if (nextState.playingDate) {
      refreshDayElement(nextState.playingDate);
    }
  };

  const closeDrawer = (): void => {
    embedManager.stop();
    if (activeDrawer) {
      activeDrawer.drawerEl.remove();
      activeDrawer = null;
    }
    setPlayback(INITIAL_PLAYBACK_SLICE);
  };

  const handlePlaybackUpdate = (event: PlaybackUpdateEvent): void => {
    setPlayback(onPlaybackUpdate(playback, event));
  };

  const openAndPlayDay = (discoveredDay: DiscoveredCalendarDay, weekIndex: number): void => {
    const activation = resolveDiscoveredDayActivation(discoveredDay);
    setPlayback(activation.playback);
    refreshDayElement(discoveredDay.date);

    const targetWeekWrap = weekWraps[weekIndex];
    if (!targetWeekWrap) {
      return;
    }

    if (!activeDrawer || activeDrawer.weekIndex !== weekIndex) {
      if (activeDrawer) {
        activeDrawer.drawerEl.remove();
      }
      activeDrawer = createInlineDrawer(weekIndex, closeDrawer);
      targetWeekWrap.append(activeDrawer.drawerEl);
    }

    updateDrawerMetadata(activeDrawer, discoveredDay, activation);
    if (activation.shouldPlayEmbed) {
      embedManager.playInMount(
        activeDrawer.embedMountEl,
        weekIndex,
        discoveredDay.track.spotify_uri,
        handlePlaybackUpdate,
      );
    } else {
      embedManager.stop();
    }
  };

  const handleDayActivation = async (date: string, weekIndex: number): Promise<void> => {
    const currentDay = daysByDate.get(date);
    if (!currentDay || currentDay.state === "locked") {
      return;
    }

    setInlineNotice(null);

    if (currentDay.state === "discovered") {
      openAndPlayDay(currentDay, weekIndex);
      return;
    }

    if (discoveringDates.has(date)) {
      return;
    }

    discoveringDates.add(date);
    refreshDayElement(date);

    try {
      const response = await fetch(
        `/api/calendars/${encodeURIComponent(shareLink)}/days/${encodeURIComponent(date)}/discover`,
        {
          method: "POST",
          headers: { Accept: "application/json" },
        },
      );

      if (!response.ok) {
        let message = "Could not open this Calendar Day right now. Please try again.";
        try {
          const errorBody = (await response.json()) as ApiError;
          if (errorBody.message) {
            message = errorBody.message;
          }
        } catch {
          // Keep default error message when response body is not JSON.
        }
        setInlineNotice(message);
        return;
      }

      const discovered = (await response.json()) as DiscoveredCalendarDay;
      daysByDate.set(date, discovered);
      discoveredCounterEl.textContent = `${countDiscovered()} / ${totalCount} discovered`;
      openAndPlayDay(discovered, weekIndex);
    } catch {
      setInlineNotice("Unable to reach the server. Check your connection and try again.");
    } finally {
      discoveringDates.delete(date);
      refreshDayElement(date);
    }
  };

  const timelineScroll = createElement("div", "timeline-scroll");
  const timeline = createElement("div", "week-strips-timeline");

  const headerRow = createElement("div", "week-strip-header-row");
  headerRow.append(createElement("div", "week-strip-header-gutter", "Month"));
  for (const weekday of WEEKDAY_LABELS) {
    headerRow.append(createElement("div", "week-strip-header-weekday", weekday));
  }
  timeline.append(headerRow);

  const timelineDays: TimelineCalendarDay[] = calendar.days.map((calendarDay) => ({
    ...parseIsoDate(calendarDay.date),
    calendarDay,
  }));
  const rows = buildWeekStripRows(timelineDays);

  for (const [weekIndex, row] of rows.entries()) {
    const weekWrap = createElement("div", "week-strip-week-wrap");
    const weekRow = createElement("div", "week-strip-week-row");

    const gutter = createElement(
      "div",
      row.isCrossMonth ? "week-strip-gutter cross-month" : "week-strip-gutter",
    );
    if (row.isCrossMonth) {
      const firstMonth = row.monthsInWeek[0] ?? "";
      const secondMonth = row.monthsInWeek[1] ?? "";
      gutter.append(
        createElement("span", undefined, firstMonth),
        createElement("span", "week-strip-gutter-arrow", "↓"),
        createElement("span", undefined, secondMonth),
      );
    } else {
      gutter.textContent = row.monthsInWeek[0] ?? "";
    }
    weekRow.append(gutter);

    for (const position of row.positions) {
      if (!position) {
        const placeholder = createElement("div", "calendar-day out-of-range");
        placeholder.setAttribute("aria-hidden", "true");
        weekRow.append(placeholder);
      } else {
        const dayEl = createElement("article", "calendar-day");
        const date = position.item.calendarDay.date;
        dayBindings.set(date, { el: dayEl, position, weekIndex });
        populateCalendarDayElement(
          dayEl,
          position,
          position.item.calendarDay,
          calendar.current_date,
          false,
          false,
        );

        dayEl.addEventListener("click", () => {
          void handleDayActivation(date, weekIndex);
        });
        dayEl.addEventListener("keydown", (event) => {
          if (event.target instanceof HTMLAnchorElement) {
            return;
          }
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            void handleDayActivation(date, weekIndex);
          }
        });

        weekRow.append(dayEl);
      }
    }

    weekWrap.append(weekRow);
    weekWraps.push(weekWrap);
    timeline.append(weekWrap);
  }

  timelineScroll.append(timeline);
  wrapper.append(timelineScroll);
  container.replaceChildren(wrapper);
}

export function renderVisitorCalendarView(container: HTMLElement, shareLink: string): void {
  const load = async (): Promise<void> => {
    container.replaceChildren(createElement("p", "loading-state", "Loading calendar..."));

    try {
      const response = await fetch(`/api/calendars/${encodeURIComponent(shareLink)}`, {
        headers: { Accept: "application/json" },
      });

      if (response.status === 404) {
        renderNotFound(container);
        return;
      }

      if (!response.ok) {
        let message = "An unexpected server error occurred while loading this Calendar.";
        try {
          const errorBody = (await response.json()) as ApiError;
          if (errorBody.message) {
            message = errorBody.message;
          }
        } catch {
          // Keep default error message when response body is not JSON.
        }
        renderLoadError(container, message, () => {
          void load();
        });
        return;
      }

      const calendar = (await response.json()) as CalendarResponse;
      renderCalendar(container, shareLink, calendar);
    } catch {
      renderLoadError(
        container,
        "Unable to reach the server. Check your connection and try again.",
        () => {
          void load();
        },
      );
    }
  };

  void load();
}
