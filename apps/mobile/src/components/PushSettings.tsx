import { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';

import { keepPush, pushAll, pushOn, pushPlace, setPush, testPush } from '../platform/push';
import { useApp, useClient } from '../state/app';
import { Btn, SwitchRow } from './ui';

/** Notices with the app closed: on or off, which ones, and a way to try them. */
export function PushSettings() {
  const { t, colors } = useApp();
  const client = useClient();
  const [on, setOn] = useState(pushOn);
  const [all, setAll] = useState(pushAll);
  const [note, setNote] = useState('');
  const [failed, setFailed] = useState(false);
  const place = pushPlace();

  if (place === 'none') return null;
  if (place !== 'ready') {
    return (
      <Text style={[styles.text, { color: colors.textSecondary }]}>
        {place === 'install' ? t.pushInstall : t.alertsBlocked}
      </Text>
    );
  }

  const attempt = async (work: () => Promise<void>, done: string) => {
    setNote('');
    try {
      await work();
      setFailed(false);
      setNote(done);
      return true;
    } catch (e) {
      const why = e instanceof Error ? e.message : String(e);
      setFailed(true);
      setNote(why === 'denied' ? t.alertsBlocked : t.pushFailed(why));
      return false;
    }
  };
  const change = async (nextOn: boolean, nextAll: boolean) => {
    const before = { on, all };
    setOn(nextOn);
    setAll(nextAll);
    if (await attempt(() => setPush(client, nextOn, nextAll), '')) return;
    setOn(before.on);
    setAll(before.all);
  };

  return (
    <>
      <SwitchRow label={t.pushOn} value={on} onChange={(next) => void change(next, all)} />
      {on ? <SwitchRow label={t.pushAll} value={all} onChange={(next) => void change(true, next)} /> : null}
      {note ? (
        <Text style={[styles.text, { color: failed ? colors.danger : colors.textSecondary }]}>{note}</Text>
      ) : null}
      {on ? (
        <View style={styles.pad}>
          <Btn
            label={t.pushTest}
            onPress={() =>
              void attempt(async () => {
                await keepPush(client);
                await testPush(client);
              }, t.pushTested)
            }
          />
        </View>
      ) : null}
    </>
  );
}

const styles = StyleSheet.create({
  text: { fontSize: 14, paddingHorizontal: 14, paddingVertical: 6, lineHeight: 20 },
  pad: { padding: 12 },
});
