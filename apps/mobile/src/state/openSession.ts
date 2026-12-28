import type { Client } from '../lib/api';

const STEP_MS = 400;
const LOOKS = 50;

/** Waits for a session asked for just now: Hangar opens it on its own time. */
export async function sessionShown(client: Client, id: string): Promise<boolean> {
  for (let i = 0; i < LOOKS; i++) {
    await new Promise((done) => setTimeout(done, STEP_MS));
    const list = await client.sessions().catch(() => null);
    if (list?.sessions.some((s) => s.id === id)) return true;
  }
  return false;
}
