import { axis, lineDiff, parseBlock, short } from '../blocks';

const parse = (value: unknown) => parseBlock('hangar', JSON.stringify(value))?.body;

describe('parseBlock', () => {
  it('leaves other languages, bad JSON and unknown types as code', () => {
    expect(parseBlock('json', '{"type":"json","data":1}')).toBeNull();
    for (const bad of ['{', '[]', '"x"', '{"type":"video"}', '{"type":"stats","items":[]}', '{"type":"json"}', '{"type":"image"}']) {
      expect(parseBlock('hangar', bad)).toBeNull();
    }
  });

  it('reads options with their title', () => {
    const block = parseBlock('Hangar', '{"type":"options","title":"Base","options":[{"name":"Postgres","pros":["SQL"],"recommended":true}]}');
    expect(block?.title).toBe('Base');
    expect(block?.body).toEqual({
      type: 'options',
      options: [{ name: 'Postgres', summary: '', pros: ['SQL'], cons: [], cost: '', recommended: true }],
    });
  });

  it('gives a figure the tone of its sign unless it has one', () => {
    const body = parse({ type: 'stats', items: [{ label: 'a', value: 1, delta: '+2' }, { delta: '-2' }, { delta: '-2', tone: 'success' }] });
    expect(body?.type === 'stats' && body.items.map((i) => i.tone)).toEqual(['ok', 'danger', 'ok']);
  });

  it('fills the labels a chart lacks and refuses a kind it does not know', () => {
    const body = parse({ type: 'chart', labels: ['a'], series: [{ values: [1, '2', null] }] });
    expect(body).toMatchObject({ kind: 'bar', labels: ['a', '2', '3'], series: [{ name: 'Serie 1', values: [1, 2, 0] }] });
    expect(parse({ type: 'chart', kind: 'radar', labels: ['a'], series: [{ values: [1] }] })).toBeUndefined();
  });

  it('ties a flow and skips an edge to nowhere', () => {
    const body = parse({ type: 'flow', nodes: [{ id: 'a' }, { id: 'b', label: 'Pago' }], edges: [{ from: 'a', to: 'b', label: 'x' }, { from: 'a', to: 'z' }] });
    expect(body?.type === 'flow' && body.nodes[0]).toEqual({ label: 'a', tone: 'neutral', to: [{ label: 'x', node: 'Pago' }] });
  });

  it('reads the words agents use for a status', () => {
    const steps = ['passed', 'in_progress', 'blocked', 'later'].map((status) => ({ label: status, status }));
    const body = parse({ type: 'steps', steps });
    expect(body?.type === 'steps' && body.steps.map((s) => s.status)).toEqual(['done', 'doing', 'failed', 'todo']);
  });

  it('puts folders first in a tree', () => {
    const body = parse({ type: 'tree', paths: ['a.rs', 'src\\app.rs'], highlight: ['src/app.rs'] });
    expect(body?.type === 'tree' && body.rows).toEqual([
      { depth: 0, name: 'src', dir: true, highlight: false },
      { depth: 1, name: 'app.rs', dir: false, highlight: true },
      { depth: 0, name: 'a.rs', dir: false, highlight: false },
    ]);
  });

  it('opens a picture only from a path or the web', () => {
    expect(parse({ type: 'image', url: 'javascript:alert(1)' })).toBeUndefined();
    expect(parse({ type: 'image', path: 'a.png' })).toMatchObject({ path: 'a.png', url: '' });
  });

  it('reads a patch and compares two texts', () => {
    const body = parse({ type: 'diff', patch: '@@ -1 +1 @@\n-a\n+b\n c' });
    expect(body?.type === 'diff' && body.rows.map((r) => r.mark)).toEqual(['hunk', 'del', 'add', 'same']);
    expect(lineDiff('a\nb\nc\n', 'a\nx\nc\n').map((r) => r.mark + r.text)).toEqual(['samea', 'delb', 'addx', 'samec']);
  });
});

describe('axis', () => {
  it('covers the values with round steps', () => {
    expect(axis([3, 42], true)).toEqual([0, 20, 40, 60]);
    expect(axis([-5, 5], true)[0]).toBeLessThanOrEqual(-5);
    expect(axis([0], true)).toEqual([0, 0.5]);
    const flat = axis([7, 7], false);
    expect(flat[0]).toBeLessThanOrEqual(7);
    expect(flat[flat.length - 1]).toBeGreaterThanOrEqual(7);
  });
});

it('short writes big figures small', () => {
  expect([short(1200), short(12_500), short(3_400_000), short(0.126)]).toEqual(['1200', '12.5 k', '3.4 M', '0.13']);
});
