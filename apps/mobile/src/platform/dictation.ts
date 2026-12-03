// Dictation uses the browser's speech recognition; native builds rely on the keyboard's mic.

export function canDictate(): boolean {
  return false;
}

export function dictate(_lang: string, _onText: (text: string) => void, _onEnd: () => void): () => void {
  return () => {};
}
