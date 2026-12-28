// Face ID, a fingerprint or the phone's own code, through the browser's WebAuthn.
import { keyOptions, madeBody, signedBody, signOptions, type LockBody } from '../lib/lock';

/** Whether this browser can recognise him: https, and a phone with Face ID or the like. */
export async function lockPossible(): Promise<boolean> {
  if (typeof PublicKeyCredential === 'undefined' || !window.isSecureContext) return false;
  return PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable().catch(() => false);
}

/** Makes the phone's key. Null when he cancels. */
export async function makeKey(challenge: string, device: string, name: string): Promise<LockBody | null> {
  const made = await asked(() => navigator.credentials.create({ publicKey: keyOptions(challenge, device, name) }));
  if (!made) return null;
  const { clientDataJSON, getAuthenticatorData } = made.response as AuthenticatorAttestationResponse;
  const authData = getAuthenticatorData.call(made.response);
  return madeBody(made.id, { clientDataJSON, authData });
}

/** Asks him to be recognised. Null when he cancels. */
export async function recognise(challenge: string, credential: string): Promise<LockBody | null> {
  const signed = await asked(() => navigator.credentials.get({ publicKey: signOptions(challenge, credential) }));
  return signed && signedBody(signed.id, signed.response as AuthenticatorAssertionResponse);
}

async function asked(ask: () => Promise<Credential | null>): Promise<PublicKeyCredential | null> {
  try {
    return (await ask()) as PublicKeyCredential | null;
  } catch (e) {
    // The browser says the same whether he cancelled, took too long, or it wants a tap first.
    if (e instanceof DOMException && e.name === 'NotAllowedError') return null;
    throw e;
  }
}

// The grant lives as long as the page: closing the app closes the lock.
const session = () => {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
};

export const grants = {
  get: (key: string): string | null => session()?.getItem(key) ?? null,
  set(key: string, value: string | null) {
    if (value === null) session()?.removeItem(key);
    else session()?.setItem(key, value);
  },
};
