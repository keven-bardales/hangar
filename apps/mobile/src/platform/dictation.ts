// Dictation in the native builds relies on the keyboard's own microphone.

export type DictationTrouble = 'denied' | 'failed' | 'nothing';

export interface Dictation {
  /** He is done talking: what is left becomes text. */
  stop(): void;
  /** Throws away what was said. */
  cancel(): void;
}

export interface DictationOptions {
  lang: string;
  /** Turns a base64 WAV into text on the computer, when it can. */
  engine: ((wav: string) => Promise<string>) | null;
  /** Everything heard so far. */
  onText(text: string): void;
  /** The recording ended and is being turned into text. */
  onWriting(): void;
  onEnd(trouble?: DictationTrouble): void;
}

export function canDictate(_engine: boolean): boolean {
  return false;
}

export function dictate(options: DictationOptions): Dictation {
  options.onEnd('failed');
  return { stop: () => {}, cancel: () => {} };
}
