import { parseInline, parseMarkdown, safeUrl } from '../markdown';

describe('parseInline', () => {
  it('reads code, links, bold, italics and strikes', () => {
    expect(parseInline('a `x*y*` [t](https://e.io) **b** *i* ~~s~~ https://u.io/p')).toEqual([
      { kind: 'text', text: 'a ' },
      { kind: 'code', text: 'x*y*' },
      { kind: 'text', text: ' ' },
      { kind: 'link', text: 't', url: 'https://e.io' },
      { kind: 'text', text: ' ' },
      { kind: 'strong', text: 'b' },
      { kind: 'text', text: ' ' },
      { kind: 'em', text: 'i' },
      { kind: 'text', text: ' ' },
      { kind: 'strike', text: 's' },
      { kind: 'text', text: ' ' },
      { kind: 'link', text: 'https://u.io/p', url: 'https://u.io/p' },
    ]);
  });
});

describe('parseMarkdown', () => {
  it('splits headings, lists, tables, code, quotes and the footer', () => {
    const blocks = parseMarkdown(
      [
        '## Title',
        '',
        'one',
        'two',
        '- a',
        '  wrapped',
        '',
        '- b',
        '1. first',
        '| h1 | h2 |',
        '| --- | --- |',
        '| c1 | c2 |',
        '```ts',
        'const a = 1;',
        '```',
        '> quoted',
        '---',
        '📍 Estado: listo',
        '⏭️ Te necesito para: nada',
      ].join('\n'),
    );
    expect(blocks.map((b) => b.kind)).toEqual([
      'heading', 'paragraph', 'list', 'list', 'table', 'code', 'quote', 'rule', 'footer',
    ]);
    const list = blocks[2] as { items: { text: string }[][] };
    expect(list.items.map((i) => i[0].text)).toEqual(['a wrapped', 'b']);
    expect(blocks[5]).toEqual({ kind: 'code', language: 'ts', text: 'const a = 1;' });
    expect((blocks[8] as { lines: unknown[] }).lines).toHaveLength(2);
  });

  it('allows only web and mail links', () => {
    expect(safeUrl('https://x')).toBe('https://x');
    expect(safeUrl('javascript:alert(1)')).toBeNull();
  });
});
