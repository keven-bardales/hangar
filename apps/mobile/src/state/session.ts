// What a session shows beside its conversation: the files it changed and what it produced. Both
// cost the computer some work, so they are read when a session opens and when its state changes.
import { useCallback, useEffect, useRef, useState } from 'react';

import { ApiError, type Client } from '../lib/api';
import { pictures } from '../lib/chat';
import type { ChangesReply, DownloadFile, EvidenceFile, Link } from '../lib/types';
import { useClient } from './app';
import { heldChat } from './chats';

export interface EvidenceItem extends EvidenceFile {
  url: string;
}

export interface Evidence {
  items: EvidenceItem[];
  downloads: DownloadFile[];
  artifacts: Link[];
}

async function readEvidence(client: Client, id: string): Promise<Evidence> {
  try {
    const found = await client.evidence(id);
    return { artifacts: found.artifacts, downloads: found.downloads ?? [], items: found.files.map((f) => ({ ...f, url: client.mediaUrl(id, f.path, f.atMs) })) };
  } catch (e) {
    if (!(e instanceof ApiError && e.status === 404)) throw e;
    // An older Hangar has no such list; the pictures its messages name are still there.
    const chat = heldChat(client, id) ?? (await client.chat(id, 60, ''));
    if (!('turns' in chat)) return { items: [], downloads: [], artifacts: [] };
    const paths = new Set(chat.turns.filter((turn) => turn.who === 'agent').flatMap((turn) => pictures(turn.text)));
    const items = [...paths].reverse().map((path) => ({
      path,
      name: path.split(/[\\/]/).pop() ?? path,
      kind: 'image' as const,
      atMs: 0,
      url: client.pictureUrl(id, path),
    }));
    return { items, downloads: [], artifacts: [] };
  }
}

export interface Read<T> {
  found: T | null;
  error: string;
  reload(): void;
}

const AFTER_CHAT_MS = 500;

function useRead<T>(read: () => Promise<T>, again: string): Read<T> {
  const [found, setFound] = useState<T | null>(null);
  const [error, setError] = useState('');
  const reload = useCallback(() => {
    read().then(
      (value) => {
        setFound(value);
        setError('');
      },
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  }, [read]);
  const first = useRef(true);
  useEffect(() => {
    // The conversation comes first: these wait until it is on screen.
    const timer = setTimeout(reload, first.current ? AFTER_CHAT_MS : 0);
    first.current = false;
    return () => clearTimeout(timer);
  }, [reload, again]);
  return { found, error, reload };
}

/** `again` is what makes them worth reading anew, such as the session's state. */
export function useChanges(id: string, again: string): Read<ChangesReply> {
  const client = useClient();
  return useRead(
    useCallback(() => client.changes(id), [client, id]),
    again,
  );
}

export function useEvidence(id: string, again: string): Read<Evidence> {
  const client = useClient();
  return useRead(
    useCallback(() => readEvidence(client, id), [client, id]),
    again,
  );
}
