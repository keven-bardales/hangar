import { useCallback, useEffect, useRef, useState } from 'react';

import { joinHeard } from '../lib/wav';
import { canDictate, dictate, type Dictation } from '../platform/dictation';
import { useApp, useClient } from './app';

export type Hearing = 'off' | 'listening' | 'writing';

/** Dictation into a text he may have started: `read` gives it and `write` takes it with the words. */
export function useDictation(engine: boolean, read: () => string, write: (text: string) => void, say: (note: string) => void) {
  const { lang, t } = useApp();
  const client = useClient();
  const [state, setState] = useState<Hearing>('off');
  const running = useRef<Dictation | null>(null);
  const before = useRef('');

  useEffect(
    () => () => {
      running.current?.cancel();
      running.current = null;
    },
    [],
  );

  const start = useCallback(() => {
    if (running.current) return;
    say('');
    before.current = read();
    setState('listening');
    let ended = false;
    const made = dictate({
      lang,
      engine: engine ? (wav) => client.dictate(wav).then((reply) => reply.text) : null,
      onText: (heard) => write(joinHeard(before.current, heard)),
      onWriting: () => setState('writing'),
      onEnd: (trouble) => {
        ended = true;
        running.current = null;
        setState('off');
        if (trouble) say(t.dictateTrouble[trouble]);
      },
    });
    if (!ended) running.current = made;
  }, [client, engine, lang, read, say, t, write]);

  const stop = useCallback(() => running.current?.stop(), []);
  const cancel = useCallback(() => {
    if (!running.current) return;
    running.current.cancel();
    write(before.current);
  }, [write]);

  return { state, can: canDictate(engine), start, stop, cancel };
}
