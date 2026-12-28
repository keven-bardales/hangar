import { ApiError, createClient, IN_LIST, sized, joinUrl, pair, type FetchLike } from '../api';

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

describe('answering, evidence and first messages', () => {
  it('answers the question it shows once, and 409 when it already changed', async () => {
    const { client } = await paired();
    await expect(client.choose('s1', 1, 'Another question')).rejects.toMatchObject({ status: 409 });
    expect(await client.choose('s1', 1, 'Yes, raise it')).toEqual({ sent: 'Yes, raise it' });
    await expect(client.choose('s1', 1, 'Yes, raise it')).rejects.toMatchObject({ status: 409 });
  });

  it('lists the evidence and builds an address a picture can load', async () => {
    const { client, reply } = await paired();
    const { files } = await client.evidence('s1');
    expect(files.map((f) => f.kind)).toEqual(['image', 'image', 'pdf']);
    expect(client.mediaUrl('s1', '/a b/c.png')).toBe(
      BASE + '/api/sessions/s1/media?path=%2Fa%20b%2Fc.png&t=' + reply.token,
    );
    expect(sized(client.mediaUrl('s1', '/c.png', 1700), IN_LIST)).toBe(
      BASE + '/api/sessions/s1/media?path=%2Fc.png&t=' + reply.token + '&v=1700&w=480',
    );
  });

  it('opens the computer once and hands over the file its agent names', async () => {
    const { client } = await paired();
    expect((await client.sessions()).computer).toBeNull();
    const { session } = await client.computer('send me my CV');
    expect((await client.computer()).session).toBe(session);
    expect((await client.sessions()).computer).toBe(session);
    const [file] = (await client.evidence(session)).downloads ?? [];
    expect(file.name).toBe('CV Alex 2026.pdf');
    expect((await client.download(session, file.path)).size).toBeGreaterThan(0);
    await expect(client.download(session, '/etc/passwd')).rejects.toMatchObject({ status: 404 });
  });

  it('changes how an agent works, and copies it into another session', async () => {
    const { client } = await paired();
    const agent = await client.agent('s2');
    expect(agent).toMatchObject({ mode: 'default', fork: true });
    expect(agent.modes).toContain('plan');
    expect(await client.mode('s2', 'plan')).toEqual({ mode: 'plan' });
    expect((await client.agent('s2')).mode).toBe('plan');
    await expect(client.mode('s2', 'bypassPermissions')).rejects.toMatchObject({ status: 409 });
    // A question covers the line, and Shift+Tab would answer it.
    expect((await client.agent('s1')).mode).toBeNull();
    await expect(client.mode('s1', 'plan')).rejects.toMatchObject({ status: 409 });
    const { session } = await client.fork('s2');
    expect((await client.sessions()).sessions.some((s) => s.id === session)).toBe(true);
    expect((await client.withAccount('s2', 'trabajo')).session).not.toBe(session);
  });

  it('asks for the lock before anything else, and carries what opened it', async () => {
    const { client, mock } = await paired();
    const token = mock.state.devices[0].token;
    await expect(client.type('s1', 'ls')).rejects.toMatchObject({ status: 403 });
    let grant: string | null = null;
    const onLocked = jest.fn();
    const phone = createClient({ base: 'http://pc', token, fetch: mock.fetch, unlock: () => grant, onLocked });
    const answer = { credential: 'k', clientData: 'c', authData: 'a' };
    await phone.lock({ do: 'challenge' });
    grant = (await phone.lock({ do: 'on', ...answer })).grant ?? null;
    expect(await phone.lockState()).toEqual({ on: true, unlocked: true, credential: 'k' });
    expect(phone.mediaUrl('s1', '/a.png')).toMatch(/&u=g1$/);

    const { session } = await phone.newTerminal('s1');
    expect(await phone.type(session, 'ls\n')).toEqual({ typed: true });
    const screen = await phone.live(session, 200);
    if (!('lines' in screen)) throw new Error('nothing drawn');
    expect(screen).toMatchObject({ shell: true, asleep: false });
    expect(JSON.stringify(screen.lines)).toContain('packages');
    expect(await phone.live(session, 200, screen.version)).toEqual({ same: true });

    grant = null;
    await expect(phone.sessions()).rejects.toMatchObject({ status: 423 });
    expect(onLocked).toHaveBeenCalledTimes(1);
    await phone.lock({ do: 'challenge' });
    grant = (await phone.lock({ do: 'open', ...answer, signature: 's' })).grant ?? null;
    expect((await phone.sessions()).sessions).not.toHaveLength(0);
    expect(await phone.lock({ do: 'off' })).toEqual({ on: false });
  });

  it('turns the notices of a closed app on, tries one and turns them off', async () => {
    const { client } = await paired();
    const endpoint = 'https://web.push.apple.com/abc';
    expect(await client.pushState(endpoint)).toMatchObject({ on: false });
    await client.push({ do: 'on', endpoint, p256dh: 'p', auth: 'a', origin: BASE, all: true });
    expect(await client.pushState(endpoint)).toMatchObject({ on: true, all: true });
    await client.push({ do: 'test', endpoint });
    await client.push({ do: 'off', endpoint });
    expect(await client.pushState(endpoint)).toMatchObject({ on: false });
    await expect(client.push({ do: 'test', endpoint })).rejects.toThrow('activados');
  });

  it('starts a session with its first message', async () => {
    const { client, mock } = await paired();
    expect(await client.newChat('Logo ideas', 'Give me three')).toMatchObject({ asked: true });
    const made = mock.state.sessions[mock.state.sessions.length - 1];
    expect(mock.state.chats[made.id][0].text).toBe('Give me three');
  });
});
