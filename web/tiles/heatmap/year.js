// A year of days as squares. Plain data; tested alone. A day is counted from 1970, and its
// week begins on Sunday.

const DAY = 86_400_000;

/** The day that it is now for this device, and how far its clock is ahead of UTC. */
export function today(now = new Date()) {
  const ahead = 0 - now.getTimezoneOffset() * 60_000;
  return { day: Math.floor((now.getTime() + ahead) / DAY), ahead };
}

export const dateOf = (day) => new Date(day * DAY);
/** 0 is Sunday. The first of January 1970 was a Thursday. */
export const weekday = (day) => (day + 4) % 7;

/** A day in words. */
export const inWords = (day, how) => dateOf(day).toLocaleDateString(undefined, { ...how, timeZone: "UTC" });

/**
 * `points` are [day, value]. Gives the days of the last `weeks` weeks as [day, value or null],
 * and what is known about all of them: the average, the highest, and the limits between the
 * four colours.
 */
export function yearOf(points, last, weeks = 53) {
  const known = new Map(points);
  const first = last - weekday(last) - (weeks - 1) * 7;
  const days = Array.from({ length: last - first + 1 }, (_, i) => [first + i, known.get(first + i) ?? null]);
  const values = days.flatMap(([, value]) => value ?? []).toSorted((a, b) => a - b);
  if (!values.length) return { days, limits: [], average: null, highest: null };
  return {
    days,
    limits: [0.3, 0.6, 0.85].map((share) => values[Math.floor(share * values.length)]),
    average: values.reduce((sum, value) => sum + value, 0) / values.length,
    highest: days.reduce((best, one) => ((one[1] ?? -Infinity) > (best[1] ?? -Infinity) ? one : best)),
  };
}

/** From 1 to 4; 0 for a day without readings. */
export const shade = (value, limits) => (value === null ? 0 : 1 + limits.filter((limit) => value >= limit).length);

/** How large the squares are and how many weeks fit: the whole year if it stays readable. */
export function fitting(width, height) {
  const tall = Math.max(11, Math.min(24, Math.floor(height / 7)));
  const all = Math.floor(width / 53);
  const size = all >= 10 ? Math.min(all, tall) : Math.min(tall, 16);
  return { size, gap: size > 12 ? 3 : 2, weeks: Math.max(1, Math.min(53, Math.floor(width / size))) };
}
