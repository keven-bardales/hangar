// The conversations read since the app opened, kept in memory so opening one again shows it at
// once while Hangar is asked what changed. They are never written to the phone.
import type { Client } from '../lib/api';
import { Recent } from '../lib/recent';
import type { Chat } from '../lib/types';

/** Turns a conversation opens with. */
export const FIRST_TURNS = 60;

const held = new Recent<Chat>(12);
const key = (client: Client, id: string) => client.base + ' ' + id;

export const heldChat = (client: Client, id: string) => held.get(key(client, id));
export const holdChat = (client: Client, chat: Chat) => held.set(key(client, chat.id), chat);
export const forgetChats = () => held.clear();

/** Reads these conversations one after another, so tapping one finds it there. */
export async function warmChats(client: Client, ids: string[]) {
  for (const id of ids) {
    try {
      const reply = await client.chat(id, FIRST_TURNS, heldChat(client, id)?.version ?? '');
      if ('turns' in reply) holdChat(client, reply);
    } catch {
      return;
    }
  }
}
