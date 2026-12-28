// The files an agent names, on their way to the phone.
import type { DownloadFile, Turn } from './types';

/** A size as people say it, with the comma of Spanish. */
export function size(bytes: number, lang: 'es' | 'en' = 'es'): string {
  const units = ['B', 'KB', 'MB', 'GB'];
  let value = bytes;
  let at = 0;
  while (value >= 1000 && at < units.length - 1) {
    value /= 1024;
    at += 1;
  }
  const text = at && value < 10 ? value.toFixed(1) : String(Math.round(value));
  return (lang === 'es' ? text.replace('.', ',') : text) + ' ' + units[at];
}

/** The ones the agent's last message names, which are the answer to what he asked for. */
export function namedLast(downloads: DownloadFile[], turns: Turn[]): DownloadFile[] {
  let at = turns.length - 1;
  while (at >= 0 && (turns[at].who !== 'agent' || !turns[at].text)) at -= 1;
  const text = turns[at]?.text ?? '';
  // Nothing after he asked for something else.
  if (turns.slice(at + 1).some((turn) => turn.who === 'user')) return [];
  return downloads.filter((file) => text.includes(file.name));
}
