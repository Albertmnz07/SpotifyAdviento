import type { ApiError, CalendarDay, CalendarResponse } from "./contracts/api.js";
import { createElement } from "./dom.js";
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

function renderCalendarDay(
  position: WeekStripPosition<TimelineCalendarDay>,
  currentDate: string,
): HTMLElement {
  const { item, isSeamLeft, showMonthTag, monthAccentIndex } = position;
  const { calendarDay } = item;
  const isToday = calendarDay.date === currentDate;

  const dayEl = createElement("article", "calendar-day");
  dayEl.dataset["date"] = calendarDay.date;
  dayEl.dataset["state"] = calendarDay.state;
  dayEl.classList.add(monthAccentIndex === 0 ? "month-accent-a" : "month-accent-b");

  if (isSeamLeft) {
    dayEl.classList.add("month-seam-left");
  }

  const topRow = createElement("div", "day-top");
  const leftMeta = createElement("div", "day-top-left");
  leftMeta.append(createElement("span", "day-num", String(item.day)));
  if (showMonthTag) {
    const monthTag = createElement(
      "span",
      item.day === 1 ? "day-month-tag month-start" : "day-month-tag",
      item.monthShort,
    );
    leftMeta.append(monthTag);
  }
  topRow.append(leftMeta);

  if (isToday) {
    topRow.append(createElement("span", "today-badge", "Today"));
  }
  dayEl.append(topRow);

  if (calendarDay.state === "locked") {
    dayEl.classList.add("state-locked");
    dayEl.setAttribute("aria-disabled", "true");
    const lockBody = createElement("div", "day-state-body");
    lockBody.append(
      createElement("span", "lock-indicator", "Locked"),
      createElement("span", "day-hint", "Unlocks on this date"),
    );
    dayEl.append(lockBody);
  } else if (calendarDay.state === "available") {
    dayEl.classList.add("state-available");
    const availBody = createElement("div", "day-state-body");
    availBody.append(
      createElement("span", "available-indicator", "Ready to discover"),
      createElement("span", "day-hint", "Track hidden until opened"),
    );
    dayEl.append(availBody);
  } else {
    dayEl.classList.add("state-discovered");
    const { track } = calendarDay;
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
    footer.append(createElement("span", "spotify-attribution", "Spotify"));

    const openLink = createElement("a", "open-spotify-link", "Open in Spotify");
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

  const wrapper = createElement("section", "visitor-calendar");

  const header = createElement("header", "cal-header");
  const titleGroup = createElement("div");
  titleGroup.append(createElement("h1", "cal-title", calendar.title));

  const subtitle = createElement("div", "cal-subtitle");
  subtitle.append(
    createElement(
      "span",
      "cal-date-range",
      formatIsoDateRange(calendar.start_date, calendar.end_date),
    ),
    createElement("span", "pill", `Timezone: ${calendar.timezone}`),
    createElement("span", "pill green", `${discoveredCount} / ${totalCount} discovered`),
  );
  titleGroup.append(subtitle);
  header.append(titleGroup);
  wrapper.append(header);

  const legend = createElement("div", "legend");
  const legendEntries: ReadonlyArray<readonly [string, string]> = [
    ["locked", "Locked"],
    ["available", "Available"],
    ["discovered", "Discovered"],
  ];
  for (const [dotClass, label] of legendEntries) {
    const item = createElement("span", "legend-item");
    item.append(createElement("span", `dot ${dotClass}`), document.createTextNode(label));
    legend.append(item);
  }
  wrapper.append(legend);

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

  for (const row of rows) {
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
