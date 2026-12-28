// The app's lock: when it closes on its own, and the shapes WebAuthn wants.
import { fromBase64Url, toBase64Url } from './push';

/** Put away this long, the app asks for Face ID again. */
export const AWAY_MS = 5 * 60 * 1000;

/** Whether coming back after being hidden since `hiddenAt` finds it closed. */
export function closesAfter(hiddenAt: number | null, now: number): boolean {
  return hiddenAt !== null && now - hiddenAt >= AWAY_MS;
}

/** What makes the phone's key. The browser ties it to this address, so only this page uses it. */
export function keyOptions(challenge: string, device: string, name: string): PublicKeyCredentialCreationOptions {
  return {
    challenge: fromBase64Url(challenge),
    rp: { name: 'Hangar' },
    user: { id: new TextEncoder().encode(device), name, displayName: name },
    pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
    authenticatorSelection: { authenticatorAttachment: 'platform', userVerification: 'required', residentKey: 'preferred' },
    attestation: 'none',
    timeout: 60_000,
  };
}

/** What asks him to be recognised with the key already made. */
export function signOptions(challenge: string, credential: string): PublicKeyCredentialRequestOptions {
  return {
    challenge: fromBase64Url(challenge),
    allowCredentials: [{ type: 'public-key', id: fromBase64Url(credential), transports: ['internal'] }],
    userVerification: 'required',
    timeout: 60_000,
  };
}

/** The body of `POST /api/lock` that turns it on. */
export const madeBody = (id: string, made: { clientDataJSON: ArrayBuffer; authData: ArrayBuffer }) => ({
  do: 'on' as const,
  credential: id,
  clientData: toBase64Url(made.clientDataJSON),
  authData: toBase64Url(made.authData),
});

/** The one that opens it. */
export const signedBody = (
  id: string,
  signed: { clientDataJSON: ArrayBuffer; authenticatorData: ArrayBuffer; signature: ArrayBuffer },
) => ({
  do: 'open' as const,
  credential: id,
  clientData: toBase64Url(signed.clientDataJSON),
  authData: toBase64Url(signed.authenticatorData),
  signature: toBase64Url(signed.signature),
});

export type LockBody =
  | { do: 'challenge' | 'off' | 'close' }
  | ReturnType<typeof madeBody>
  | ReturnType<typeof signedBody>;
