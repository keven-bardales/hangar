import { router } from 'expo-router';
import { Linking, ScrollView, StyleSheet, Text, View } from 'react-native';

import { age } from '../lib/format';
import type { Session } from '../lib/types';
import { useApp } from '../state/app';
import { useSessionActions } from './sessionActions';
import { Empty, Strip } from './ui';

/** Past this the agent is about to compact its conversation. */
const NEARLY_FULL = 80;

/** Where a session runs, how full its context is, and its terminal and files. */
export function Details({ session }: { session: Session | undefined }) {
  const { t, colors, lang } = useApp();
  const openActions = useSessionActions();
  if (!session) return <Empty busy text={t.reading} />;
  const facts = [
    [t.factProject, session.project],
    [t.factBranch, session.branch],
    [t.factModel, session.model],
    [t.factLast, age(session.quietMs ?? session.idleMs, lang)],
  ].filter((fact): fact is [string, string] => !!fact[1]);
  const full = session.context;
  return (
    <ScrollView contentContainerStyle={styles.body}>
      {typeof full === 'number' ? (
        <View style={styles.context}>
          <Text style={{ color: colors.text, fontSize: 14, fontWeight: '500' }}>{t.contextUsed(full)}</Text>
          <View style={[styles.meter, { backgroundColor: colors.selected }]}>
            <View
              style={{
                width: `${full}%`,
                height: '100%',
                backgroundColor: full > NEARLY_FULL ? colors.needs : colors.working,
              }}
            />
          </View>
        </View>
      ) : null}
      {facts.map(([name, value]) => (
        <View key={name} style={[styles.fact, { borderColor: colors.border }]}>
          <Text style={{ color: colors.textSecondary, fontSize: 14 }}>{name}</Text>
          <Text selectable style={[styles.value, { color: colors.text }]}>
            {value}
          </Text>
        </View>
      ))}
      <View style={styles.links}>
        <Strip icon="branch" label={t.agentsTitle} onPress={() => router.push(`/agents?session=${session.id}`)} />
        <Strip icon="terminal" label={t.terminal} onPress={() => router.push(`/terminal/${session.id}`)} />
        <Strip icon="folder" label={t.tabTree} onPress={() => router.push(`/code/${session.id}`)} />
        <Strip icon="code" label={t.tabCommits} onPress={() => router.push(`/code/${session.id}?tab=commits`)} />
        {session.links.map((link) => (
          <Strip key={link.url} icon="external" label={link.label} onPress={() => void Linking.openURL(link.url)} />
        ))}
        <Strip
          icon="more"
          label={t.options}
          onPress={() => openActions(session, { inChat: true, onClosed: () => router.replace('/') })}
        />
      </View>
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  body: { paddingTop: 14, paddingBottom: 24 },
  context: { paddingHorizontal: 14, paddingBottom: 10, gap: 8 },
  meter: { height: 8, borderRadius: 4, overflow: 'hidden' },
  fact: {
    minHeight: 44,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 14,
    marginHorizontal: 14,
    borderBottomWidth: StyleSheet.hairlineWidth,
  },
  value: { flex: 1, textAlign: 'right', fontSize: 14 },
  links: { paddingTop: 12 },
});
