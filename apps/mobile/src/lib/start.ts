// Names for the work he asks for from the phone, taken from his own words.
import type { Worktree } from './types';

const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, ' ')
    .trim();

/** The first words of what he asked, as part of a branch name. */
export function slug(text: string, words = 5): string {
  return plain(text).split(' ').filter(Boolean).slice(0, words).join('-').slice(0, 48);
}

/** The prefix most branches of the repository have, such as `alex/`. */
export function branchPrefix(trees: Worktree[], repoPath: string): string {
  const counts = new Map<string, number>();
  for (const tree of trees) {
    const at = tree.branch.indexOf('/');
    if (tree.repoPath !== repoPath || at < 1) continue;
    const prefix = tree.branch.slice(0, at + 1);
    counts.set(prefix, (counts.get(prefix) ?? 0) + 1);
  }
  return [...counts].sort((a, b) => b[1] - a[1])[0]?.[0] ?? 'feat/';
}

/** A free chat's name: the start of what he asked, whole words only. */
export function chatName(text: string): string {
  const line = text.trim().split('\n')[0];
  return line.length <= 48 ? line : line.slice(0, 48).replace(/\s+\S*$/, '');
}
