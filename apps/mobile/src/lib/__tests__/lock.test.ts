import { AWAY_MS, closesAfter, keyOptions, madeBody, signOptions } from '../lock';

describe('the lock', () => {
  it('closes after the app was away for a while', () => {
    expect(closesAfter(null, 1e9)).toBe(false);
    expect(closesAfter(1000, 1000 + AWAY_MS - 1)).toBe(false);
    expect(closesAfter(1000, 1000 + AWAY_MS)).toBe(true);
  });

  it('asks for the phone itself to recognise him, with the challenge of the server', () => {
    const made = keyOptions('AQID', 'd1', 'Hangar');
    expect([...new Uint8Array(made.challenge as ArrayBuffer)]).toEqual([1, 2, 3]);
    expect(made.authenticatorSelection).toMatchObject({ authenticatorAttachment: 'platform', userVerification: 'required' });
    expect(made.pubKeyCredParams).toEqual([{ type: 'public-key', alg: -7 }]);
    const asked = signOptions('AQID', 'BAU');
    expect(asked.userVerification).toBe('required');
    expect([...new Uint8Array(asked.allowCredentials![0].id as ArrayBuffer)]).toEqual([4, 5]);
  });

  it('sends what the browser gave in base64url', () => {
    const bytes = new Uint8Array([251, 255]).buffer;
    expect(madeBody('id', { clientDataJSON: bytes, authData: bytes })).toEqual({
      do: 'on',
      credential: 'id',
      clientData: '-_8',
      authData: '-_8',
    });
  });
});
