import { Linking } from 'react-native';

import { useApp } from '../state/app';
import { Btn } from './ui';

/** The native app hands a video to the system's player. */
export function Video({ url, still }: { url: string; still?: boolean }) {
  const { t } = useApp();
  if (still) return null;
  return <Btn icon="play" label={t.playVideo} onPress={() => void Linking.openURL(url)} />;
}
