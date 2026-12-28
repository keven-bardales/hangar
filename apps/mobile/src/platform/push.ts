// Notices with the app closed exist only in the web build, through the browser's push service.
import type { Client } from '../lib/api';
import type { PushPlace } from '../lib/push';

export const pushOn = (): boolean => false;
export const pushAll = (): boolean => false;
export const pushPlace = (): PushPlace => 'none';
export async function setPush(_client: Client, _on: boolean, _all: boolean): Promise<void> {}
export async function keepPush(_client: Client): Promise<void> {}
export async function testPush(_client: Client): Promise<void> {}
export function onNoticeTapped(_open: (path: string) => void): () => void {
  return () => {};
}
