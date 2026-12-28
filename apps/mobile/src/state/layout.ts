import { useWindowDimensions } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { notchSide } from '../platform/notch';

/** From here on two things fit side by side: a phone turned sideways, or a tablet. */
const WIDE = 640;
/** What the rounded corners need on the side without the camera. */
const CORNER = 14;

/** Whether the screen shows two panes, and the margins its edges need. */
export function useLayout() {
  const { width } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const notch = notchSide();
  return {
    wide: width >= WIDE,
    top: insets.top,
    // The home bar floats over the last rows; the whole inset would be an empty strip.
    bottom: Math.max(8, insets.bottom - 12),
    left: notch === 'right' ? Math.min(insets.left, CORNER) : insets.left,
    right: notch === 'left' ? Math.min(insets.right, CORNER) : insets.right,
  };
}
