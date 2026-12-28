import { router } from 'expo-router';
import { useEffect, useState } from 'react';
import { ScrollView, StyleSheet, Text, View } from 'react-native';

import { AskBox } from '../../components/AskBox';
import { Btn, Chip, Empty, Header, SectionTitle } from '../../components/ui';
import { useApp, useClient } from '../../state/app';
import { useLayout } from '../../state/layout';
import { useLive } from '../../state/live';
import { sessionShown } from '../../state/openSession';

/** The first message to "Mi computadora", the agent of the home folder. */
export default function Computer() {
  const { t, colors } = useApp();
  const client = useClient();
  const live = useLive();
  const layout = useLayout();
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    live.setScreen('other');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const start = async () => {
    setBusy(true);
    setError('');
    try {
      const { session } = await client.computer(text.trim());
      if (await sessionShown(client, session)) {
        await live.refresh();
        router.replace(`/session/${session}`);
        return;
      }
      setError(t.stillCreating);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
    setBusy(false);
  };

  return (
    <View style={styles.fill}>
      <Header title={t.computer} />
      {busy ? (
        <Empty busy text={t.computerOpening} />
      ) : (
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={[styles.body, layout.wide && styles.wide, { paddingBottom: layout.bottom + 16 }]}
        >
          <View style={layout.wide && styles.half}>
            <Text style={[styles.what, { color: colors.textSecondary }]}>{t.computerWhat}</Text>
            <AskBox text={text} setText={setText} placeholder={t.newWhat} />
          </View>
          <View style={layout.wide && styles.half}>
            <SectionTitle text={t.computerExamples} />
            <View style={styles.chips}>
              {t.computerAsks.map((words) => (
                <Chip key={words} label={words} onPress={() => setText(words)} />
              ))}
            </View>
            {error ? <Text style={[styles.error, { color: colors.danger }]}>{error}</Text> : null}
            <View style={styles.go}>
              <Btn tone="primary" label={t.newStart} disabled={!text.trim()} onPress={() => void start()} />
            </View>
          </View>
        </ScrollView>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  body: { paddingTop: 10 },
  wide: { flexDirection: 'row', alignItems: 'flex-start' },
  half: { flex: 1, minWidth: 0 },
  what: { fontSize: 14, lineHeight: 20, paddingHorizontal: 14, paddingBottom: 10 },
  chips: { flexDirection: 'row', flexWrap: 'wrap', gap: 8, paddingHorizontal: 12 },
  error: { fontSize: 14, paddingHorizontal: 14, paddingTop: 12 },
  go: { padding: 12 },
});
