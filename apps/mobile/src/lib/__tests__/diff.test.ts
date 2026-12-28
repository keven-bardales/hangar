import { commentsMessage, diffLines, totals } from '../diff';

const data = jest.requireActual<{ patch: string }>('../../../mock/data');

test('a patch keeps the numbers of the new file, and of the old one for what was removed', () => {
  expect(diffLines(data.patch)).toEqual([
    { kind: 'same', no: 3, text: '/* Large carts take 4 s. */' },
    { kind: 'same', no: 4, text: 'export const config = {' },
    { kind: 'del', no: 5, text: '  timeout: 3000,' },
    { kind: 'add', no: 5, text: '  timeout: 10000,' },
    { kind: 'same', no: 6, text: '};' },
  ]);
});

test('a second hunk says where it is, and a removed line that starts with dashes is not a file name', () => {
  const lines = diffLines('--- a/x.sql\n+++ b/x.sql\n@@ -1,1 +1,0 @@\n--- old note\n@@ -9,1 +8,1 @@ function total()\n same\n');
  expect(lines).toEqual([
    { kind: 'del', no: 1, text: '-- old note' },
    { kind: 'hunk', no: 0, text: 'function total()' },
    { kind: 'same', no: 8, text: 'same' },
  ]);
});

test('a new file without hunks counts from its first line, and an empty patch has none', () => {
  expect(diffLines('--- /dev/null\n+++ b/n.md\n+# Notes\n+\n')).toEqual([
    { kind: 'add', no: 1, text: '# Notes' },
    { kind: 'add', no: 2, text: '' },
  ]);
  expect(diffLines('')).toEqual([]);
});

test('comments become one message that names each line and its code', () => {
  expect(
    commentsMessage('Fix this:', [
      { path: 'a.ts', no: 5, code: '  const x = `y`;', text: ' name it ' },
      { path: 'b.ts', no: 9, code: '', text: 'why?' },
    ]),
  ).toBe("Fix this:\n\n- `a.ts:5` (`const x = 'y';`): name it\n- `b.ts:9`: why?");
});

test('totals skip the files git does not count', () => {
  const files = [
    { path: 'a', status: 'M', untracked: false, added: 2, removed: 1 },
    { path: 'b.png', status: 'M', untracked: false },
  ];
  expect(totals(files)).toEqual({ files: 2, added: 2, removed: 1 });
});
