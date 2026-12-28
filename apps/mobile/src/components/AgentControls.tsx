import { router } from 'expo-router';
import { useEffect, useState } from 'react';
import { ScrollView, StyleSheet, Text, View } from 'react-native';

import type { AgentReply, PermissionMode, Session } from '../lib/types';
import { useApp, useClient } from '../state/app';
import { useLive } from '../state/live';
import { sessionShown } from '../state/openSession';
import { Btn, Chip, Empty, SectionTitle } from './ui';

const MODELS = [
  { name: 'Opus', value: 'opus' },
  { name: 'Sonnet', value: 'sonnet' },
  { name: 'Haiku', value: 'haiku' },
];
const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const;

/** What a session's agent runs with: stop it, its model, effort, permissions and account. */
export function AgentControls({ session, close }: { session: Session; close: () => void }) {
  const { t, colors } = useApp();
  const client = useClient();
  const { refresh } = useLive();
  const [agent, setAgent] = useState<AgentReply | null>(null);
  const [busy, setBusy] = useState('');
  const [note, setNote] = useState({ text: '', bad: false });

  useEffect(() => {
    let on = true;
    client.agent(session.id).then(
      (found) => on && setAgent(found),
      (e: unknown) => on && setNote({ text: e instanceof Error ? e.message : String(e), bad: true }),
    );
    return () => {
      on = false;
    };
  }, [client, session.id]);

  const attempt = async (doing: string, act: () => Promise<string>) => {
    if (busy) return;
    setBusy(doing);
    setNote({ text: '', bad: false });
    try {
      setNote({ text: await act(), bad: false });
    } catch (e) {
      setNote({ text: e instanceof Error ? e.message : String(e), bad: true });
    }
    setBusy('');
  };
  const command = (words: string) =>
    void attempt(words, async () => {
      await client.say(session.id, words);
      return t.agentAsked(words);
    });
  const setMode = (mode: PermissionMode) =>
    void attempt(mode, async () => {
      const found = await client.mode(session.id, mode);
      setAgent((held) => (held ? { ...held, mode: found.mode } : held));
      return '';
    });
  const openNew = (doing: string, ask: () => Promise<{ session: string }>) =>
    void attempt(doing, async () => {
      const made = await ask();
      if (!(await sessionShown(client, made.session))) return t.stillCreating;
      await refresh();
      close();
      router.push(`/session/${made.session}`);
      return '';
    });

  if (!agent) return note.text ? <Note note={note} /> : <Empty busy text={t.reading} />;
  if (agent.asleep) return <Note note={{ text: t.agentAsleep, bad: false }} />;
  return (
    <ScrollView style={styles.fits} contentContainerStyle={styles.body}>
      {session.state === 'working' ? (
        <View style={styles.pad}>
          <Btn
            icon="stop"
            tone="danger"
            label={t.agentStop}
            onPress={() =>
              void attempt('stop', async () => {
                await client.key(session.id, 'esc');
                return t.agentStopped;
              })
            }
          />
        </View>
      ) : null}
      <SectionTitle text={t.agentModel + (agent.model ? ': ' + agent.model : '')} />
      <View style={styles.chips}>
        {MODELS.map((m) => (
          <Chip key={m.value} label={m.name} onPress={() => command('/model ' + m.value)} />
        ))}
      </View>
      <SectionTitle text={t.agentEffort} />
      <View style={styles.chips}>
        {EFFORTS.map((level) => (
          <Chip key={level} label={t.effort[level]} onPress={() => command('/effort ' + level)} />
        ))}
      </View>
      <SectionTitle text={t.agentMode} />
      {agent.mode ? (
        <>
          <View style={styles.chips}>
            {agent.modes.map((mode) => (
              <Chip key={mode} label={t.mode[mode]} on={mode === agent.mode} onPress={() => setMode(mode)} />
            ))}
          </View>
          <Text style={[styles.what, { color: colors.textSecondary }]}>{t.modeWhat[agent.mode]}</Text>
        </>
      ) : (
        <Text style={[styles.what, { color: colors.textSecondary }]}>{t.modeHidden}</Text>
      )}
      <SectionTitle text={t.agentNew} />
      <View style={styles.chips}>
        {agent.fork ? <Chip label={t.agentFork} onPress={() => openNew('fork', () => client.fork(session.id))} /> : null}
        {agent.accounts.map((name) => (
          <Chip
            key={name}
            label={t.agentAccount(name)}
            onPress={() => openNew(name, () => client.withAccount(session.id, name))}
          />
        ))}
      </View>
      <Text style={[styles.what, { color: colors.textSecondary }]}>{busy ? t.agentBusy : t.agentNewWhat}</Text>
      {note.text ? <Note note={note} /> : null}
    </ScrollView>
  );
}

function Note({ note }: { note: { text: string; bad: boolean } }) {
  const { colors } = useApp();
  return (
    <Text accessibilityRole="alert" style={[styles.what, { color: note.bad ? colors.danger : colors.text }]}>
      {note.text}
    </Text>
  );
}

const styles = StyleSheet.create({
  fits: { flexGrow: 0, flexShrink: 1 },
  body: { paddingBottom: 12 },
  pad: { paddingHorizontal: 14, paddingBottom: 4 },
  chips: { flexDirection: 'row', flexWrap: 'wrap', gap: 8, paddingHorizontal: 14 },
  what: { fontSize: 13.5, lineHeight: 19, paddingHorizontal: 16, paddingTop: 8 },
});
