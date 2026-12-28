import { namedLast, size } from '../files';
import type { DownloadFile, Turn } from '../types';

const file = (name: string): DownloadFile => ({ path: '/h/' + name, name, bytes: 1, atMs: 0 });
const says = (who: Turn['who'], text: string): Turn => ({ who, at: '', text, steps: [] });

it('says a size the way people do', () => {
  expect([0, 999, 1536, 250_000, 5_400_000].map((b) => size(b))).toEqual(['0 B', '999 B', '1,5 KB', '244 KB', '5,1 MB']);
  expect(size(1536, 'en')).toBe('1.5 KB');
});

it('offers the files of the last answer, and none once he asked for something else', () => {
  const files = [file('cv.pdf'), file('old.zip')];
  const turns = [says('agent', 'at /h/old.zip'), says('user', 'and the CV?'), says('agent', 'at /h/cv.pdf'), says('agent', '')];
  expect(namedLast(files, turns).map((f) => f.name)).toEqual(['cv.pdf']);
  expect(namedLast(files, [...turns, says('user', 'thanks')])).toEqual([]);
  expect(namedLast(files, [])).toEqual([]);
});
