import type { Lang } from './i18n';

/** How long ago, in the short form a card has room for. */
export function age(ms: number, lang: Lang = 'es'): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return lang === 'es' ? 'ahora' : 'now';
  const m = Math.round(s / 60);
  if (m < 60) return m + ' min';
  const h = Math.round(m / 60);
  if (h < 24) return h + ' h';
  return Math.round(h / 24) + ' d';
}

/** How long something takes, to the minute: "3 h 12 min". */
export function span(ms: number): string {
  const minutes = Math.floor(Math.max(0, ms) / 60_000);
  if (minutes < 1) return '< 1 min';
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return [h ? h + ' h' : '', m ? m + ' min' : ''].filter(Boolean).join(' ');
}

/** The hour a turn was written, with the day when it was not today. */
export function clock(at: string, lang: Lang = 'es', now: Date = new Date()): string {
  const when = new Date(at);
  if (Number.isNaN(when.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  const hour = pad(when.getHours()) + ':' + pad(when.getMinutes());
  if (when.toDateString() === now.toDateString()) return hour;
  const months =
    lang === 'es'
      ? ['ene', 'feb', 'mar', 'abr', 'may', 'jun', 'jul', 'ago', 'sep', 'oct', 'nov', 'dic']
      : ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  return when.getDate() + ' ' + months[when.getMonth()] + ' ' + hour;
}

/** A date from `/api/devices`, which may be seconds, milliseconds or an ISO string. */
export function when(value: number | string, lang: Lang = 'es'): string {
  let date: Date;
  if (typeof value === 'number') date = new Date(value < 1e12 ? value * 1000 : value);
  else date = new Date(value);
  if (Number.isNaN(date.getTime())) return String(value);
  return clock(date.toISOString(), lang);
}
