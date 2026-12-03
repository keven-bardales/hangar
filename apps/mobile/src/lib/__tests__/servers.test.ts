import { memoryStore, serverStore } from '../servers';

describe('serverStore', () => {
  it('adds a server, keeps its token apart and makes it active', async () => {
    const kv = memoryStore();
    const store = serverStore(kv);
    await store.add({ base: 'https://a.ts.net', token: 'tok-a', device: 'd1' });
    const active = await store.active();
    expect(active).toMatchObject({ base: 'https://a.ts.net', token: 'tok-a', device: 'd1', host: 'a.ts.net' });
    expect(kv.dump()['hangar.servers']).not.toContain('tok-a');
  });

  it('switches between servers and replaces one paired twice', async () => {
    const store = serverStore(memoryStore());
    const a = await store.add({ base: 'https://a', token: '1' });
    await store.add({ base: 'https://b', token: '2' });
    expect((await store.active())?.base).toBe('https://b');
    await store.setActive(a.id);
    expect((await store.active())?.token).toBe('1');
    await store.add({ base: 'https://a', token: '3' });
    expect(await store.list()).toHaveLength(2);
    expect((await store.active())?.token).toBe('3');
  });

  it('forgets a server and falls back to the one left', async () => {
    const kv = memoryStore();
    const store = serverStore(kv);
    const a = await store.add({ base: 'https://a', token: '1' });
    const b = await store.add({ base: 'https://b', token: '2' });
    await store.remove(b.id);
    expect((await store.active())?.id).toBe(a.id);
    expect(kv.dump()['hangar.token.' + b.id]).toBeUndefined();
    await store.remove(a.id);
    expect(await store.active()).toBeNull();
  });

  it('records the machine name and survives a corrupt list', async () => {
    const store = serverStore(memoryStore({ 'hangar.servers': '{not json' }));
    expect(await store.list()).toEqual([]);
    const a = await store.add({ base: 'https://a', token: '1' });
    await store.rename(a.id, 'studio');
    expect((await store.active())?.host).toBe('studio');
  });
});
