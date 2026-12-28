import { useCallback, useEffect, useRef, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';

import { useApp } from '../state/app';
import { Btn } from './ui';

/** What shows instead of Hangar until he is recognised. */
export function LockScreen() {
  const { t, colors, server, openLock, disconnectThis } = useApp();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const tried = useRef(false);

  const open = useCallback(async () => {
    setBusy(true);
    setError('');
    try {
      await openLock();
    } catch (e) {
      setError(t.lockFailed(e instanceof Error ? e.message : String(e)));
    }
    setBusy(false);
  }, [openLock, t]);

  useEffect(() => {
    if (tried.current) return;
    tried.current = true;
    // Asks by itself once; where the browser wants a tap first, the button is there.
    const first = setTimeout(() => void open(), 250);
    return () => clearTimeout(first);
  }, [open]);

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Text accessibilityRole="header" style={[styles.title, { color: colors.text }]}>
        Hangar
      </Text>
      <Text style={[styles.text, { color: colors.textSecondary }]}>{t.lockWhat(server?.host ?? '')}</Text>
      <Btn tone="primary" label={busy ? t.lockAsking : t.lockOpen} disabled={busy} onPress={() => void open()} />
      {error ? (
        <>
          <Text accessibilityRole="alert" style={[styles.text, { color: colors.danger }]}>
            {error}
          </Text>
          <Text style={[styles.text, { color: colors.textSecondary }]}>{t.lockLost}</Text>
          <Btn tone="quiet" label={t.lockForget} onPress={() => void disconnectThis()} />
        </>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1, alignItems: 'center', justifyContent: 'center', gap: 16, padding: 28 },
  title: { fontSize: 28, fontWeight: '700' },
  text: { fontSize: 15, lineHeight: 21, textAlign: 'center', maxWidth: 340 },
});
