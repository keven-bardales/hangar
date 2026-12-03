import { ApiError, createClient, joinUrl, pair, type FetchLike } from '../api';

// eslint-disable-next-line @typescript-eslint/no-require-imports
const { createMock } = require('../../../mock/handler');

const BASE = 'http://127.0.0.1:4478';

function setup() {
  const mock = createMock({ now: () => Date.parse('2026-12-02T12:00:00Z') });
  const fetch = mock.fetch as FetchLike;
  return { mock, fetch };
}

async function paired() {
  const { mock, fetch } = setup();
  const reply = await pair(BASE, '123456', 'test phone', fetch);
  let revoked = 0;
  const client = createClient({ base: BASE, token: reply.token, fetch, onUnauthorized: () => revoked++ });
  return { mock, fetch, client, reply, revoked: () => revoked };
}

describe('joinUrl', () => {
  it('keeps exactly one slash between base and path', () => {
    expect(joinUrl('http://h:1/', '/api/x')).toBe('http://h:1/api/x');
    expect(joinUrl('http://h:1', 'api/x')).toBe('http://h:1/api/x');
  });
});

describe('pair', () => {
  it('trades a code for a token and a device id', async () => {
    const { fetch, mock } = setup();
    const reply = await pair(BASE, ' 123456 ', 'phone', fetch);
    expect(reply.token).toMatch(/^[0-9a-f]{64}$/);
    expect(reply.device).toBe('d1');
    expect(mock.state.devices[0].name).toBe('phone');
  });

  it('reports 401 for a wrong code and 401 again once the code was used', async () => {
    const { fetch } = setup();
    await expect(pair(BASE, '000000', 'p', fetch)).rejects.toMatchObject({ status: 401 });
    await pair(BASE, '123456', 'p', fetch);
    await expect(pair(BASE, '123456', 'p', fetch)).rejects.toMatchObject({ status: 401 });
  });

  it('reports 410 for an expired code', async () => {
    let now = 0;
    const mock = createMock({ now: () => now });
    now = 10 * 60 * 1000;
    await expect(pair(BASE, '123456', 'p', mock.fetch)).rejects.toMatchObject({ status: 410 });
  });

  it('reports 429 after too many tries', async () => {
    const { fetch } = setup();
    for (let i = 0; i < 20; i++) await pair(BASE, 'x' + i, 'p', fetch).catch(() => {});
    const error = await pair(BASE, 'y', 'p', fetch).catch((e: ApiError) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(429);
  });
});

describe('client', () => {
  it('sends the token header and reads the session list', async () => {
    const { client } = await paired();
    const list = await client.sessions();
    expect(list.sessions.map((s) => s.id)).toEqual(['s1', 's2', 's3', 's4']);
    expect(list.notices).toBe(1);
    expect(list.views[0].name).toBe('api work');
  });

  it('calls onUnauthorized and throws ApiError 401 when the device is revoked', async () => {
    const { client, revoked, mock } = await paired();
    mock.state.devices = [];
    await expect(client.sessions()).rejects.toMatchObject({ status: 401, message: 'token inválido' });
    expect(revoked()).toBe(1);
  });

  it('gets only the fingerprint when the conversation did not change', async () => {
    const { client } = await paired();
    const first = await client.chat('s1', 60, '');
    expect('turns' in first && first.turns.length).toBe(4);
    const second = await client.chat('s1', 60, first.version);
    expect(second).toEqual({ same: true, version: first.version });
  });

  it('carries the server error text on a refusal', async () => {
    const { client } = await paired();
    await expect(client.say('s1', '   ')).rejects.toMatchObject({
      status: 400,
      message: 'no hay nada que enviar',
    });
    await expect(client.say('nope', 'hi')).rejects.toMatchObject({ status: 404 });
  });

  it('saves a file only with the stamp it was read with', async () => {
    const { client } = await paired();
    const file = await client.file('s1', 'README.md');
    const saved = await client.save('s1', 'README.md', '# changed\n', file.stamp as string);
    expect(saved.saved).toBe(true);
    await expect(client.save('s1', 'README.md', 'again', file.stamp as string)).rejects.toMatchObject({
      status: 409,
      message: 'el archivo cambió en disco',
    });
  });

  it('refuses secrets and keys outside the allow-list', async () => {
    const { client } = await paired();
    await expect(client.file('s1', '.env')).rejects.toMatchObject({ status: 403 });
    // @ts-expect-error a key the server does not accept
    await expect(client.key('s1', 'ctrl-z')).rejects.toMatchObject({ status: 400 });
  });

  it('lists devices with the current one marked and revokes one', async () => {
    const { client, reply } = await paired();
    const devices = await client.devices();
    expect(devices).toEqual([expect.objectContaining({ id: reply.device, current: true })]);
    await client.revoke(reply.device);
    await expect(client.info()).rejects.toMatchObject({ status: 401 });
  });

  it('encodes paths and builds the picture URL with the token', async () => {
    const { client } = await paired();
    const tree = await client.tree('s1', 'src/checkout');
    expect(tree.entries.map((e) => e.name)).toEqual(['cart.ts', 'handler.ts']);
    expect(client.pictureUrl('s1', '/a b.png')).toMatch(
      /^http:\/\/127\.0\.0\.1:4478\/api\/sessions\/s1\/picture\?path=%2Fa%20b\.png&t=[0-9a-f]{64}$/,
    );
  });

  it('passes the commit sha and the untracked flag to the patch route', async () => {
    const calls: string[] = [];
    const { mock } = setup();
    const spy: FetchLike = (input, init) => {
      calls.push(String(input));
      return mock.fetch(input, init);
    };
    const client = createClient({ base: BASE, token: 'f'.repeat(64), fetch: spy });
    await client.patch('s1', 'src/a.ts', 'abc123', false);
    await client.patch('s1', 'src/b.ts', undefined, true);
    expect(calls).toEqual([
      BASE + '/api/sessions/s1/patch?path=src%2Fa.ts&sha=abc123',
      BASE + '/api/sessions/s1/patch?path=src%2Fb.ts&new=1',
    ]);
  });
});
