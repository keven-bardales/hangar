import { useEffect, useState } from 'react';
import { ActivityIndicator, StyleSheet, Text, View } from 'react-native';

import { useApp } from '../state/app';
import type { Hearing } from '../state/useDictation';
import { Btn, IconBtn } from './ui';

/** Over the box while he dictates: that it listens, for how long, and how to end it. */
export function DictationBar({ state, onStop, onCancel }: { state: Hearing; onStop: () => void; onCancel: () => void }) {
  const { t, colors } = useApp();
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (state !== 'listening') return;
    const timer = setInterval(() => setSeconds((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [state]);
  if (state === 'off') return null;
  const time = Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0');
  return (
    <View style={[styles.bar, { backgroundColor: colors.panel }]} accessibilityLiveRegion="polite">
      <IconBtn icon="close" label={t.cancel} onPress={onCancel} />
      {state === 'writing' ? (
        <ActivityIndicator color={colors.textSecondary} />
      ) : (
        <View style={[styles.dot, { backgroundColor: colors.danger }]} />
      )}
      <Text numberOfLines={1} style={[styles.said, { color: colors.text }]}>
        {state === 'writing' ? t.dictateWriting : t.dictateListening}
      </Text>
      <Text style={{ color: colors.textSecondary, fontSize: 14, fontVariant: ['tabular-nums'] }}>{time}</Text>
      {state === 'listening' ? <Btn small tone="primary" label={t.dictateStop} onPress={onStop} /> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  bar: { flexDirection: 'row', alignItems: 'center', gap: 10, marginHorizontal: 8, paddingRight: 10, minHeight: 48, borderRadius: 16 },
  dot: { width: 10, height: 10, borderRadius: 5 },
  said: { flex: 1, minWidth: 0, fontSize: 15 },
});
