import { router, useFocusEffect, useLocalSearchParams } from 'expo-router';
import { useCallback, useState } from 'react';
import { Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import { Empty, Header, SectionTitle } from '../../components/ui';
import { nested } from '../../lib/agents';
import { ApiError } from '../../lib/api';
import { span } from '../../lib/format';
import type { AgentsReply, Subagent } from '../../lib/types';
import { useApp, useClient } from '../../state/app';
import { useLayout } from '../../state/layout';
import { useLive } from '../../state/live';
import { usePoll } from '../../state/poll';

/** The computer looks this often too. */
const EVERY_MS = 3000;

/** The subagents of every session, or of `?session=`: who works, on what and since when. */
export default function Agents() {
  const { t, colors } = useApp();
  const client = useClient();
  const live = useLive();
  const layout = useLayout();
  const { session } = useLocalSearchParams<{ session?: string }>();
  const [found, setFound] = useState<AgentsReply | null>(null);
  const [error, setError] = useState('');

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []),
  );
  usePoll(
    async () => {
      try {
        setFound(await client.agents(session));
        setError('');
      } catch (e) {
        const old = e instanceof ApiError && e.status === 404;
        setError(old ? t.agentsOld : e instanceof Error ? e.message : String(e));
      }
    },
    () => EVERY_MS,
  );

  const titleOf = (id: string) => live.sessions.find((s) => s.id === id)?.title ?? '';
  const all = found?.agents ?? [];
  const working = all.filter((a) => a.state === 'running');
  const ended = all.filter((a) => a.state !== 'running').sort((a, b) => b.lastMs - a.lastMs);
  const sessions = [...new Set(working.map((a) => a.session))];
  const card = (agent: Subagent, named: boolean, depth = 0) => (
    <Card key={agent.session + agent.id} agent={agent} depth={depth} now={found?.nowMs ?? 0} title={named ? titleOf(agent.session) : ''} />
  );
  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header title={t.agentsTitle} sub={session ? titleOf(session) : found ? t.agentsWorking(working.length) : ''} />
      <ScrollView contentContainerStyle={{ paddingTop: 6, paddingBottom: layout.bottom + 16 }}>
        {error || !all.length ? <Empty busy={!found && !error} text={error || (found ? t.agentsNone : t.reading)} /> : null}
        {sessions.map((id) => (
          <View key={id}>
            {session ? null : <SectionTitle text={titleOf(id)} />}
            {nested(working.filter((a) => a.session === id)).map(({ agent, depth }) => card(agent, false, depth))}
          </View>
        ))}
        {ended.length ? <SectionTitle text={t.agentsEnded} /> : null}
        {ended.map((a) => card(a, !session))}
      </ScrollView>
    </View>
  );
}

function Card({ agent, now, title, depth }: { agent: Subagent; now: number; title: string; depth: number }) {
  const { t, colors } = useApp();
  const working = agent.state === 'running';
  const tint = working
    ? agent.quiet
      ? colors.needs
      : colors.working
    : agent.state === 'finished'
      ? colors.done
      : colors.danger;
  const still = now - agent.lastMs;
  const when = working
    ? t.agentFor(span(now - agent.startedMs))
    : t.agentState[agent.state] + ' ' + t.agentAgo(span(still)) + ', ' + t.agentTook(span(agent.lastMs - agent.startedMs));
  return (
    <Pressable
      accessibilityRole="button"
      onPress={() => router.push(`/session/${agent.session}`)}
      style={({ pressed }) => [
        styles.card,
        depth ? styles.nested : null,
        { backgroundColor: pressed ? colors.hover : agent.quiet ? colors.attention : colors.panel },
      ]}
    >
      <View style={styles.top}>
        <View style={[styles.dot, { backgroundColor: tint }]} />
        <Text numberOfLines={2} style={[styles.name, { color: colors.text }]}>
          {agent.name}
        </Text>
      </View>
      <Text style={[styles.line, { color: colors.textSecondary }]}>{when}</Text>
      {agent.quiet ? (
        <Text style={[styles.line, styles.strong, { color: colors.needs }]}>{t.agentStill(span(still))}</Text>
      ) : agent.waiting ? (
        <Text style={[styles.line, { color: colors.textSecondary }]}>{t.agentWaits}</Text>
      ) : null}
      {agent.doing ? (
        <Text numberOfLines={2} style={[styles.line, { color: colors.text }]}>
          {agent.doing}
        </Text>
      ) : null}
      <Text numberOfLines={1} style={[styles.small, { color: colors.textTertiary }]}>
        {[title, agent.kind, t.agentTools(agent.tools)].filter(Boolean).join(', ')}
      </Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  card: { marginHorizontal: 12, marginVertical: 4, paddingHorizontal: 14, paddingVertical: 11, borderRadius: 16, gap: 3 },
  nested: { marginLeft: 30 },
  top: { flexDirection: 'row', alignItems: 'center', gap: 9 },
  dot: { width: 9, height: 9, borderRadius: 5 },
  name: { flex: 1, fontSize: 15.5, lineHeight: 20, fontWeight: '600' },
  line: { paddingLeft: 18, fontSize: 13.5, lineHeight: 18 },
  strong: { fontWeight: '600' },
  small: { paddingLeft: 18, fontSize: 12.5, lineHeight: 17 },
});
