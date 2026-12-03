import { highlight, languageOf } from '../highlight';

describe('highlight', () => {
  it('colours keywords, strings, numbers, types and calls', () => {
    const [line] = highlight('const s: string = "a/b" + go(1);', 'ts');
    const kinds = line.filter((t) => t.k).map((t) => [t.k, t.t]);
    expect(kinds).toEqual([
      ['k', 'const'],
      ['y', 'string'],
      ['s', '"a/b"'],
      ['f', 'go'],
      ['n', '1'],
    ]);
  });

  it('keeps a block comment and a template literal across lines', () => {
    const lines = highlight('/* a\nb */ x\n`t\nu` y', 'ts');
    expect(lines[0]).toEqual([{ k: 'c', t: '/* a' }]);
    expect(lines[1][0]).toEqual({ k: 'c', t: 'b */' });
    expect(lines[3][0]).toEqual({ k: 's', t: 'u`' });
  });

  it('treats a comment quote and an unknown language safely', () => {
    expect(highlight("# it's", 'py')[0]).toEqual([{ k: 'c', t: "# it's" }]);
    expect(highlight('plain text', 'zz')[0]).toEqual([{ k: '', t: 'plain text' }]);
  });

  it('reads the language from a path', () => {
    expect(languageOf('src/a.test.TSX')).toBe('tsx');
    expect(languageOf('Makefile')).toBe('');
  });
});
