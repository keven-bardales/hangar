import { base64Of, joinHeard, mono, wavOf } from '../wav';

it('writes a 16 kHz mono WAV', () => {
  const bytes = wavOf(new Float32Array([0, 1, -2]));
  const view = new DataView(bytes.buffer);
  expect(String.fromCharCode(...bytes.slice(0, 4), ...bytes.slice(8, 12))).toBe('RIFFWAVE');
  expect([view.getUint16(22, true), view.getUint32(24, true), view.getUint32(40, true)]).toEqual([1, 16000, 6]);
  expect([view.getInt16(44, true), view.getInt16(46, true), view.getInt16(48, true)]).toEqual([0, 32767, -32767]);
});

it('joins two channels', () => {
  expect([...mono([new Float32Array([1, 0]), new Float32Array([0, 0.5])])]).toEqual([0.5, 0.25]);
});

it('writes a long recording as base64', () => {
  const bytes = new Uint8Array(100_000).fill(7);
  expect(Uint8Array.from(atob(base64Of(bytes)), (c) => c.charCodeAt(0))).toEqual(bytes);
});

it('puts one space before what was heard', () => {
  expect(joinHeard('Hola', ' qué tal ')).toBe('Hola qué tal');
  expect(joinHeard('Hola ', 'qué tal')).toBe('Hola qué tal');
  expect(joinHeard('', 'qué tal')).toBe('qué tal');
  expect(joinHeard('Hola', ' ')).toBe('Hola');
});
