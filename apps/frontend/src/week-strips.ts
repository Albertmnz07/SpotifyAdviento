export const WEEKDAY_LABELS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;

const MONTH_SHORT_NAMES = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
] as const;

export interface ParsedCalendarDate {
  iso: string;
  year: number;
  month: number; // 1..=12
  day: number; // 1..=31
  weekday: number; // Monday = 0 ... Sunday = 6
  monthShort: string;
}

export type WeekStrip<D> = Array<D | null>;

export interface WeekStripPosition<D extends ParsedCalendarDate> {
  item: D;
  isSeamLeft: boolean;
  showMonthTag: boolean;
  monthAccentIndex: 0 | 1;
}

export interface WeekStripRow<D extends ParsedCalendarDate> {
  monthsInWeek: string[];
  isCrossMonth: boolean;
  positions: Array<WeekStripPosition<D> | null>;
}

export function parseIsoDate(iso: string): ParsedCalendarDate {
  const parts = iso.split("-");
  const year = Number(parts[0] ?? 0);
  const month = Number(parts[1] ?? 1);
  const day = Number(parts[2] ?? 1);
  const utcDate = new Date(Date.UTC(year, month - 1, day));
  const weekday = (utcDate.getUTCDay() + 6) % 7;
  const monthShort = MONTH_SHORT_NAMES[month - 1] ?? "";

  return {
    iso,
    year,
    month,
    day,
    weekday,
    monthShort,
  };
}

export function formatIsoDateRange(startIso: string, endIso: string): string {
  const start = parseIsoDate(startIso);
  const end = parseIsoDate(endIso);

  if (startIso === endIso) {
    return `${start.monthShort} ${start.day}, ${start.year}`;
  }
  if (start.year === end.year && start.month === end.month) {
    return `${start.monthShort} ${start.day}–${end.day}, ${start.year}`;
  }
  if (start.year === end.year) {
    return `${start.monthShort} ${start.day} – ${end.monthShort} ${end.day}, ${start.year}`;
  }
  return `${start.monthShort} ${start.day}, ${start.year} – ${end.monthShort} ${end.day}, ${end.year}`;
}

// Adapted from the multi-month calendar grid prototype (Variant C — Week-Strips Timeline)
export function buildWeekStrips<
  D extends { iso: string; year: number; month: number; day: number; weekday: number },
>(days: readonly D[]): WeekStrip<D>[] {
  const weeks: WeekStrip<D>[] = [];
  let current: WeekStrip<D> = Array.from<D | null>({ length: 7 }).fill(null);

  for (const d of days) {
    if (d.weekday === 0 && current.some(Boolean)) {
      weeks.push(current);
      current = Array.from<D | null>({ length: 7 }).fill(null);
    }
    current[d.weekday] = d;
  }
  if (current.some(Boolean)) {
    weeks.push(current);
  }
  return weeks;
}

export function buildWeekStripRows<D extends ParsedCalendarDate>(
  days: readonly D[],
): WeekStripRow<D>[] {
  const firstDay = days[0];
  if (!firstDay) {
    return [];
  }

  const monthOrder = new Map<string, number>();
  for (const d of days) {
    const key = `${d.year}-${d.month}`;
    if (!monthOrder.has(key)) {
      monthOrder.set(key, monthOrder.size);
    }
  }

  const weeks = buildWeekStrips(days);
  return weeks.map((week) => {
    const monthsInWeek: string[] = [];
    for (const d of week) {
      if (d && !monthsInWeek.includes(d.monthShort)) {
        monthsInWeek.push(d.monthShort);
      }
    }

    const positions = week.map((d, colIdx): WeekStripPosition<D> | null => {
      if (!d) {
        return null;
      }
      const prev = colIdx > 0 ? (week[colIdx - 1] ?? null) : null;
      const isSeamLeft = prev !== null && prev.month !== d.month;
      const showMonthTag = isSeamLeft || d.day === 1 || d.iso === firstDay.iso;
      const monthIdx = monthOrder.get(`${d.year}-${d.month}`) ?? 0;
      const monthAccentIndex: 0 | 1 = monthIdx % 2 === 0 ? 0 : 1;

      return {
        item: d,
        isSeamLeft,
        showMonthTag,
        monthAccentIndex,
      };
    });

    return {
      monthsInWeek,
      isCrossMonth: monthsInWeek.length > 1,
      positions,
    };
  });
}
