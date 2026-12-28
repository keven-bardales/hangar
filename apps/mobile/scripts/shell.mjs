// Lists every file the app needs to open, for the service worker (public/sw.js) to keep on the
// phone. Run after `expo export -p web`: `node scripts/shell.mjs [dist]`.
import { readdirSync, writeFileSync } from 'node:fs';
import { join, posix } from 'node:path';

const dist = process.argv[2] ?? 'dist';
const files = ['_expo/static', 'assets'].flatMap((folder) => {
  try {
    return readdirSync(join(dist, folder), { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => '/' + posix.join(...join(entry.parentPath, entry.name).slice(join(dist).length + 1).split(/[\\/]/)));
  } catch {
    return [];
  }
});
writeFileSync(join(dist, 'shell.json'), JSON.stringify(files.sort()));
console.log(`shell.json: ${files.length} files`);
