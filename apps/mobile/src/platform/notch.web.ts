/**
 * Which side the camera is on with the phone turned. iOS reports the same inset on both sides;
 * knowing this gives the free one back to the app.
 */
export function notchSide(): 'left' | 'right' | null {
  const turned = (window as unknown as { orientation?: number }).orientation;
  return turned === 90 ? 'left' : turned === -90 ? 'right' : null;
}
