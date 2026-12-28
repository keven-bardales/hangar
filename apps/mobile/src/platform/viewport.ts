/** Native apps get the keyboard from KeyboardAvoidingView; only the web page has to measure. */
export function useKeyboardOpen(): boolean {
  return false;
}
