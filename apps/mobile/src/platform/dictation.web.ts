// Dictation in the browser. Its own speech recognition writes the words as he says them. Where
// it does not exist or refuses, and in an app on an iPhone's home screen, the phone records and
// the engine on the computer turns the recording into text.
import { base64Of, mono, WAV_RATE, wavOf } from '../lib/wav';
import type { Dictation, DictationOptions, DictationTrouble } from './dictation';

export type { Dictation, DictationOptions, DictationTrouble } from './dictation';

/** A recording left on by mistake ends by itself. */
const LONGEST_MS = 3 * 60_000;

interface Recognition {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((event: { results: ArrayLike<ArrayLike<{ transcript: string }> & { isFinal: boolean }> }) => void) | null;
  onend: (() => void) | null;
  onerror: ((event: { error: string }) => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

type RecognitionClass = new () => Recognition;

/** Found out by trying: the browser has it and it refuses to work here. */
let refused = false;

function recognition(engine: boolean): RecognitionClass | null {
  if (typeof window === 'undefined' || refused) return null;
  // On an iPhone's home screen it is not dependable, so the computer listens when it can.
  const installed = (navigator as unknown as { standalone?: boolean }).standalone === true;
  if (installed && engine && canRecord()) return null;
  const w = window as unknown as { SpeechRecognition?: RecognitionClass; webkitSpeechRecognition?: RecognitionClass };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition ?? null;
}

const canRecord = () =>
  typeof MediaRecorder !== 'undefined' && typeof navigator !== 'undefined' && !!navigator.mediaDevices?.getUserMedia;

export function canDictate(engine: boolean): boolean {
  return !!recognition(engine) || (engine && canRecord());
}

export function dictate(options: DictationOptions): Dictation {
  const Class = recognition(!!options.engine);
  if (Class) return listen(Class, options);
  if (options.engine && canRecord()) return record(options.engine, options);
  options.onEnd('failed');
  return { stop: () => {}, cancel: () => {} };
}

function listen(Class: RecognitionClass, options: DictationOptions): Dictation {
  let done = false;
  let heard = '';
  let now = '';
  let trouble: DictationTrouble | undefined;
  let next: Dictation | null = null;
  let rec: Recognition;
  let quickEnds = 0;
  const whole = () => [heard, now].map((part) => part.trim()).filter(Boolean).join(' ');

  const start = () => {
    const began = Date.now();
    rec = new Class();
    rec.lang = options.lang === 'en' ? 'en-US' : 'es-419';
    rec.interimResults = true;
    rec.continuous = true;
    rec.onresult = (event) => {
      now = Array.from(event.results, (one) => one[0].transcript.trim()).join(' ');
      options.onText(whole());
    };
    rec.onerror = (event) => {
      if (event.error === 'no-speech' || event.error === 'aborted') return;
      if (event.error === 'service-not-allowed' || event.error === 'network' || event.error === 'language-not-supported') {
        refused = true;
      }
      trouble = event.error === 'not-allowed' ? 'denied' : 'failed';
    };
    rec.onend = () => {
      heard = whole();
      now = '';
      if (refused && !done && !heard && options.engine && canRecord()) {
        next = record(options.engine, options);
        return;
      }
      quickEnds = Date.now() - began < 1000 ? quickEnds + 1 : 0;
      // It stops at a silence, and he may only be thinking.
      if (!done && !trouble && quickEnds < 3) {
        start();
        return;
      }
      options.onEnd(trouble ?? (heard ? undefined : 'nothing'));
    };
    rec.start();
  };
  start();
  return {
    stop: () => {
      done = true;
      if (next) next.stop();
      else rec.stop();
    },
    cancel: () => {
      done = true;
      if (next) {
        next.cancel();
        return;
      }
      rec.onresult = null;
      rec.onend = null;
      rec.abort();
      options.onEnd();
    },
  };
}

function record(engine: (wav: string) => Promise<string>, options: DictationOptions): Dictation {
  let recorder: MediaRecorder | null = null;
  let wanted: 'on' | 'stop' | 'cancel' = 'on';
  const parts: Blob[] = [];

  const write = async () => {
    options.onWriting();
    try {
      const sound = await new Blob(parts, { type: recorder?.mimeType }).arrayBuffer();
      // Reading it through a context of this rate also brings it to that rate.
      const audio = await new OfflineAudioContext(1, 1, WAV_RATE).decodeAudioData(sound);
      const channels = Array.from({ length: audio.numberOfChannels }, (_, i) => audio.getChannelData(i));
      const text = (await engine(base64Of(wavOf(mono(channels))))).trim();
      if ((wanted as string) === 'cancel') return;
      if (text) options.onText(text);
      options.onEnd(text ? undefined : 'nothing');
    } catch {
      if ((wanted as string) !== 'cancel') options.onEnd('failed');
    }
  };

  void navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } }).then(
    (stream) => {
      const quiet = () => stream.getTracks().forEach((track) => track.stop());
      if (wanted !== 'on') {
        quiet();
        if (wanted === 'stop') options.onEnd('nothing');
        return;
      }
      recorder = new MediaRecorder(stream);
      const limit = setTimeout(() => recorder?.stop(), LONGEST_MS);
      recorder.ondataavailable = (event) => parts.push(event.data);
      recorder.onstop = () => {
        clearTimeout(limit);
        quiet();
        if (wanted !== 'cancel') void write();
      };
      recorder.start();
    },
    (error: unknown) => {
      if (wanted !== 'cancel') options.onEnd((error as { name?: string })?.name === 'NotAllowedError' ? 'denied' : 'failed');
    },
  );
  return {
    stop: () => {
      wanted = 'stop';
      if (recorder?.state === 'recording') recorder.stop();
    },
    cancel: () => {
      wanted = 'cancel';
      if (recorder?.state === 'recording') recorder.stop();
      options.onEnd();
    },
  };
}
