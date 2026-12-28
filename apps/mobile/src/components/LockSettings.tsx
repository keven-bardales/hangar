import { useEffect, useState } from 'react';
import { StyleSheet, Text } from 'react-native';

import { lockPossible } from '../platform/lock';
import { useApp } from '../state/app';
import { SwitchRow } from './ui';

/** "Pedir Face ID", for this phone. */
export function LockSettings() {
  const { t, colors, server, hasLock, setLock } = useApp();
  const [possible, setPossible] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    void lockPossible().then(setPossible);
  }, []);

  const said = (text: string, bad = false) => (
    <Text style={[styles.text, { color: bad ? colors.danger : colors.textSecondary }]}>{text}</Text>
  );
  if (possible === null) return null;
  if (!server?.device) return said(t.lockNeedsPairing);
  if (!possible && !hasLock) return said(t.lockImpossible);
  return (
    <>
      <SwitchRow
        label={t.lockOn}
        value={hasLock}
        onChange={async (on) => {
          if (busy) return;
          setBusy(true);
          setError('');
          try {
            await setLock(on);
          } catch (e) {
            setError(t.lockFailed(e instanceof Error ? e.message : String(e)));
          }
          setBusy(false);
        }}
      />
      {said(t.lockOnWhat)}
      {error ? said(error, true) : null}
    </>
  );
}

const styles = StyleSheet.create({
  text: { fontSize: 14, paddingHorizontal: 14, paddingVertical: 6, lineHeight: 20 },
});
