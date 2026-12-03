import { normalizeBase, normalizeCode, parseLink, serverId } from '../pairing';

describe('parseLink', () => {
  it('reads the QR link of the desktop', () => {
    expect(parseLink('https://box.tail1.ts.net/#pair=ABC123')).toEqual({
      kind: 'pair',
      base: 'https://box.tail1.ts.net',
      code: 'ABC123',
    });
    expect(parseLink('http://127.0.0.1:4477/#pair=9f3a')).toEqual({
      kind: 'pair',
      base: 'http://127.0.0.1:4477',
      code: '9f3a',
    });
  });

  it('reads the legacy token link', () => {
    expect(parseLink('https://box.ts.net/?t=' + 'a'.repeat(64))).toEqual({
      kind: 'token',
      base: 'https://box.ts.net',
      token: 'a'.repeat(64),
    });
  });

  it('keeps a path prefix and drops index.html and trailing slashes', () => {
    expect(parseLink('https://h.example/hangar/index.html#pair=1')).toMatchObject({
      base: 'https://h.example/hangar',
    });
  });

  it('decodes an escaped code and ignores other hash keys', () => {
    expect(parseLink('https://h/#s=x&pair=a%2Bb')).toMatchObject({ code: 'a+b' });
  });

  it('refuses anything that is not a Hangar link', () => {
    expect(parseLink('https://h/')).toBeNull();
    expect(parseLink('hello')).toBeNull();
    expect(parseLink('ftp://h/#pair=1')).toBeNull();
    expect(parseLink('https://h/#pair=')).toBeNull();
  });
});

describe('normalizeBase', () => {
  it('adds http for local addresses and https for the rest', () => {
    expect(normalizeBase('127.0.0.1:4477')).toBe('http://127.0.0.1:4477');
    expect(normalizeBase('localhost:4477/')).toBe('http://localhost:4477');
    expect(normalizeBase('192.168.1.4:4477')).toBe('http://192.168.1.4:4477');
    expect(normalizeBase('box.tail1.ts.net')).toBe('https://box.tail1.ts.net');
  });

  it('keeps an explicit scheme and refuses junk', () => {
    expect(normalizeBase('HTTP://Box:1/')).toBe('http://Box:1');
    expect(normalizeBase('')).toBeNull();
    expect(normalizeBase('has space')).toBeNull();
  });
});

describe('normalizeCode and serverId', () => {
  it('drops spaces and dashes typed for reading', () => {
    expect(normalizeCode(' 123-456 ')).toBe('123456');
  });

  it('turns a base into a key SecureStore accepts', () => {
    expect(serverId('https://Box.tail1.ts.net:443/x')).toBe('box_tail1_ts_net_443_x');
  });
});
