import type { ApiError, CalendarDay, CalendarResponse } from "./contracts/api.js";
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

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  textContent?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) {
    node.className = className;
  }
  if (textContent !== undefined) {
    node.textContent = textContent;
  }
  return node;
}

function renderNotFound(container: HTMLElement): void {
  document.title = "Calendar Not Found — Musical Advent Calendar";
  const card = el("section", "shell-card status-panel");
  card.append(
    el("p", "shell-kicker", "404 Not Found"),
    el("h1", "shell-title", "Calendar not found"),
    el(
      "p",
      "shell-description",
      "This Share Link does not match a published Calendar. Double-check the link with the person who shared it.",
    ),
  );
  container.replaceChildren(card);
}

function renderLoadError(container: HTMLElement, message: string, onRetry: () => void): void {
  document.title = "Unable to Load Calendar — Musical Advent Calendar";
  const card = el("section", "shell-card status-panel");
  const retryButton = el("button", "retry-button", "Try again");
  retryButton.type = "button";
  retryButton.addEventListener("click", onRetry);

  card.append(
    el("p", "shell-kicker", "Temporary Error"),
    el("h1", "shell-title", "Could not load this Calendar"),
    el("p", "shell-description", message),
    retryButton,
  );
  container.replaceChildren(card);
}

function renderCalendarDay(
  position: WeekStripPosition<TimelineCalendarDay>,
  currentDate: string,
): HTMLElement {
  const { item, isSeamLeft, showMonthTag, monthAccentIndex } = position;
  const { calendarDay } = item;
  const isToday = calendarDay.date === currentDate;

  const dayEl = el("article", "calendar-day");
  dayEl.dataset["date"] = calendarDay.date;
  dayEl.dataset["state"] = calendarDay.state;
  dayEl.classList.add(monthAccentIndex === 0 ? "month-accent-a" : "month-accent-b");

  if (isSeamLeft) {
    dayEl.classList.add("month-seam-left");
  }

  if (calendarDay.state === "locked") {
    dayEl.classList.add("state-locked");
    dayEl.setAttribute("aria-disabled", "true");
  } else if (calendarDay.state === "available") {
    dayEl.classList.add("state-available");
  } else {
    dayEl.classList.add("state-discovered");
    if (!calendarDay.track.is_available) {
      dayEl.classList.add("state-unavailable");
    }
  }

  const topRow = el("div", "day-top");
  const leftMeta = el("div", "day-top-left");
  leftMeta.append(el("span", "day-num", String(item.day)));
  if (showMonthTag) {
    const monthTag = el(
      "span",
      item.day === 1 ? "day-month-tag month-start" : "day-month-tag",
      item.monthShort,
    );
    leftMeta.append(monthTag);
  }
  topRow.append(leftMeta);

  if (isToday) {
    topRow.append(el("span", "today-badge", "Today"));
  }
  dayEl.append(topRow);

  if (calendarDay.state === "locked") {
    const lockBody = el("div", "day-state-body");
    lockBody.append(
      el("span", "lock-indicator", "Locked"),
      el("span", "day-hint", "Unlocks on this date"),
    );
    dayEl.append(lockBody);
  } else if (calendarDay.state === "available") {
    const availBody = el("div", "day-state-body");
    availBody.append(
      el("span", "available-indicator", "Ready to discover"),
      el("span", "day-hint", "Track hidden until opened"),
    );
    dayEl.append(availBody);
  } else {
    const { track } = calendarDay;
    const trackRow = el("div", "track-mini");
    const coverImg = el("img", "cover-art");
    coverImg.src = track.cover_url;
    coverImg.alt = `${track.title} cover artwork`;
    coverImg.loading = "lazy";

    const trackMeta = el("div", "track-meta");
    const titleEl = el("div", "track-title", track.title);
    titleEl.title = track.title;
    const artistEl = el("div", "track-artist", track.artist);
    artistEl.title = track.artist;
    trackMeta.append(titleEl, artistEl);

    if (!track.is_available) {
      trackMeta.append(el("div", "track-unavailable-note", "Unavailable on Spotify"));
    }

    trackRow.append(coverImg, trackMeta);
    dayEl.append(trackRow);

    const footer = el("div", "status-footer");
    footer.append(el("span", "spotify-attribution", "Spotify"));

    const openLink = el("a", "open-spotify-link", "Open in Spotify");
    openLink.href = track.spotify_url;
    openLink.target = "_blank";
    openLink.rel = "noopener noreferrer";
    footer.append(openLink);

    dayEl.append(footer);
  }

  return dayEl;
}

function renderCalendar(container: HTMLElement, calendar: CalendarResponse): void {
  document.title = `${calendar.title} — Musical Advent Calendar`;

  const discoveredCount = calendar.days.filter((d) => d.state === "discovered").length;
  const totalCount = calendar.days.length;

  const wrapper = el("section", "visitor-calendar");

  const header = el("header", "cal-header");
  const titleGroup = el("div");
  titleGroup.append(el("h1", "cal-title", calendar.title));

  const subtitle = el("div", "cal-subtitle");
  subtitle.append(
    el("span", "cal-date-range", formatIsoDateRange(calendar.start_date, calendar.end_date)),
    el("span", "pill", `Timezone: ${calendar.timezone}`),
    el("span", "pill green", `${discoveredCount} / ${totalCount} discovered`),
  );
  titleGroup.append(subtitle);
  header.append(titleGroup);
  wrapper.append(header);

  const legend = el("div", "legend");
  const legendEntries: ReadonlyArray<readonly [string, string]> = [
    ["locked", "Locked"],
    ["available", "Available"],
    ["discovered", "Discovered"],
  ];
  for (const [dotClass, label] of legendEntries) {
    const item = el("span", "legend-item");
    item.append(el("span", `dot ${dotClass}`), document.createTextNode(label));
    legend.append(item);
  }
  wrapper.append(legend);

  const timelineScroll = el("div", "timeline-scroll");
  const timeline = el("div", "week-strips-timeline");

  const headerRow = el("div", "vc-header-row");
  headerRow.append(el("div", "vc-header-gutter", "Month"));
  for (const weekday of WEEKDAY_LABELS) {
    headerRow.append(el("div", "vc-header-weekday", weekday));
  }
  timeline.append(headerRow);

  const timelineDays: TimelineCalendarDay[] = calendar.days.map((calendarDay) => ({
    ...parseIsoDate(calendarDay.date),
    calendarDay,
  }));
  const rows = buildWeekStripRows(timelineDays);

  for (const row of rows) {
    const weekWrap = el("div", "vc-week-wrap");
    const weekRow = el("div", "vc-week-row");

    const gutter = el("div", row.isCrossMonth ? "vc-gutter cross-month" : "vc-gutter");
    if (row.isCrossMonth) {
      const firstMonth = row.monthsInWeek[0] ?? "";
      const secondMonth = row.monthsInWeek[1] ?? "";
      gutter.append(
        el("span", undefined, firstMonth),
        el("span", "vc-gutter-arrow", "↓"),
        el("span", undefined, secondMonth),
      );
    } else {
      gutter.textContent = row.monthsInWeek[0] ?? "";
    }
    weekRow.append(gutter);

    for (const position of row.positions) {
      if (!position) {
        const placeholder = el("div", "calendar-day out-of-range");
        placeholder.setAttribute("aria-hidden", "true");
        weekRow.append(placeholder);
      } else {
        weekRow.append(renderCalendarDay(position, calendar.current_date));
      }
    }

    weekWrap.append(weekRow);
    timeline.append(weekWrap);
  }

  timelineScroll.append(timeline);
  wrapper.append(timelineScroll);
  container.replaceChildren(wrapper);
}

export function renderVisitorCalendarView(container: HTMLElement, shareLink: string): void {
  const load = async (): Promise<void> => {
    container.replaceChildren(el("p", "loading-state", "Loading calendar..."));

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
      renderCalendar(container, calendar);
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
