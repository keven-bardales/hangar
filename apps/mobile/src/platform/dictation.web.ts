// Dictation through the browser's speech recognition, where it exists (Chrome, Safari, Edge).

interface Recognition {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((event: { results: ArrayLike<ArrayLike<{ transcript: string }> & { isFinal: boolean }> }) => void) | null;
  onend: (() => void) | null;
  onerror: (() => void) | null;
  start(): void;
  stop(): void;
}

type RecognitionClass = new () => Recognition;

function recognition(): RecognitionClass | null {
  if (typeof window === 'undefined') return null;
  const w = window as unknown as { SpeechRecognition?: RecognitionClass; webkitSpeechRecognition?: RecognitionClass };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition ?? null;
}

export function canDictate(): boolean {
  return !!recognition();
}

/** Starts listening; `onText` gets the whole transcript so far. Returns the stop function. */
export function dictate(lang: string, onText: (text: string) => void, onEnd: () => void): () => void {
  const Class = recognition();
  if (!Class) {
    onEnd();
    return () => {};
  }
  const rec = new Class();
  rec.lang = lang === 'en' ? 'en-US' : 'es-ES';
  rec.interimResults = true;
  rec.continuous = true;
  rec.onresult = (event) => {
    let text = '';
    for (let i = 0; i < event.results.length; i++) text += event.results[i][0].transcript;
    onText(text);
  };
  rec.onend = onEnd;
  rec.onerror = onEnd;
  rec.start();
  return () => rec.stop();
}
