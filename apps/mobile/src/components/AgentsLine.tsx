import { router } from 'expo-router';
import { useEffect, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { span } from '../lib/format';
import type { AgentsAtWork } from '../lib/types';
import { useApp } from '../state/app';
import { Icon } from './Icon';

const MINUTE_MS = 60_000;

/** The time, moving once a minute. */
function useMinute(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), MINUTE_MS);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/**
 * Who works behind a session, and since when; a tap lists them. With no `session` it speaks of
 * all of them.
 */
export function AgentsLine({ agents, session, compact }: { agents: AgentsAtWork; session?: string; compact: boolean }) {
  const { t, colors } = useApp();
  const now = useMinute();
  const working = compact ? String(agents.running) : t.agentsWorking(agents.running);
  const since = t.agentsSince(span(now - agents.sinceMs));
  const quiet = agents.quiet ? t.agentsQuiet(agents.quiet) : '';
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={[t.agentsWorking(agents.running), since, quiet].filter(Boolean).join(', ')}
      onPress={() => router.push(session ? `/agents?session=${session}` : '/agents')}
      style={({ pressed }) => [styles.line, { backgroundColor: pressed ? colors.hover : colors.panel }]}
    >
      <Icon name="branch" size={15} color={agents.quiet ? colors.needs : colors.working} />
      <View style={styles.words}>
        <Text style={[styles.text, styles.strong, { color: colors.text }]}>{working}</Text>
        <Text numberOfLines={1} style={[styles.text, { color: colors.textSecondary }]}>
          {since}
        </Text>
        {quiet ? <Text style={[styles.text, { color: colors.needs }]}>{quiet}</Text> : null}
      </View>
      <Icon name="chevron-right" size={15} color={colors.textTertiary} />
    </Pressable>
  );
}

const styles = StyleSheet.create({
  line: {
    minHeight: 40,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    marginHorizontal: 12,
    marginVertical: 4,
    paddingHorizontal: 12,
    paddingVertical: 6,
    borderRadius: 12,
  },
  words: { flex: 1, minWidth: 0, flexDirection: 'row', flexWrap: 'wrap', columnGap: 8 },
  text: { fontSize: 13, lineHeight: 18 },
  strong: { fontWeight: '600' },
});
