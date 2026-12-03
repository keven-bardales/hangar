import { memo } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { age } from '../lib/format';
import type { Strings, Lang } from '../lib/i18n';
import { prColor, stateColor, type Colors } from '../lib/theme';
import type { Session } from '../lib/types';
import { TOUCH } from './ui';

interface Props {
  session: Session;
  attention: boolean;
  colors: Colors;
  t: Strings;
  lang: Lang;
  onOpen: (session: Session) => void;
  onMore: (session: Session) => void;
}

/** One session: its title, where it runs, why it waits, its pull request, and its state. */
export const SessionCard = memo(function SessionCard({ session, attention, colors, t, lang, onOpen, onMore }: Props) {
  const state = session.account ? 'needs-you' : session.state;
  const tint = stateColor(colors, state);
  const place = [session.project, session.branch].filter(Boolean).join(' · ');
  const why = attention && session.waiting ? t.waiting[session.waiting] ?? session.waiting : '';
  const label = session.account ? t.chooseAccount : t.state[session.state] ?? session.state;
  return (
    <View
      style={[
        styles.card,
        {
          backgroundColor: state === 'needs-you' ? colors.attention : colors.panel,
          borderColor: colors.border,
          borderLeftColor: tint,
        },
      ]}
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={session.title}
        onPress={() => onOpen(session)}
        style={styles.body}
      >
        <View style={styles.top}>
          <Text numberOfLines={1} style={[styles.name, { color: colors.text }]}>
            {session.title}
          </Text>
          {session.unread ? <View style={[styles.dot, { backgroundColor: colors.accent }]} /> : null}
        </View>
        <Text numberOfLines={1} style={[styles.meta, { color: colors.textSecondary }]}>
          {place}
          {session.asleep && !attention ? ' · ' + t.asleep : ''}
          {why ? <Text style={{ color: tint }}>{' · ' + why}</Text> : null}
        </Text>
        <View style={styles.bottom}>
          <Text style={[styles.state, { color: tint, borderColor: tint }]}>{label}</Text>
          {session.pr ? (
            <Text style={[styles.pr, { color: prColor(colors, session.pr.state) }]}>
              PR #{session.pr.number} {session.pr.label}
            </Text>
          ) : null}
          <Text style={[styles.age, { color: colors.textTertiary }]}>
            {age(session.quietMs ?? session.idleMs, lang)}
          </Text>
        </View>
      </Pressable>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel="⋯"
        onPress={() => onMore(session)}
        style={styles.more}
        hitSlop={4}
      >
        <Text style={[styles.moreText, { color: colors.textSecondary }]}>⋯</Text>
      </Pressable>
    </View>
  );
});

const styles = StyleSheet.create({
  card: {
    flexDirection: 'row',
    marginHorizontal: 10,
    marginVertical: 4,
    borderRadius: 10,
    borderWidth: 1,
    borderLeftWidth: 4,
    overflow: 'hidden',
  },
  body: { flex: 1, paddingVertical: 10, paddingLeft: 12, gap: 3, minHeight: 72 },
  top: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  name: { flex: 1, fontSize: 16, fontWeight: '600' },
  dot: { width: 9, height: 9, borderRadius: 5 },
  meta: { fontSize: 13 },
  bottom: { flexDirection: 'row', alignItems: 'center', gap: 8, marginTop: 2 },
  state: {
    fontSize: 11,
    fontWeight: '700',
    borderWidth: 1,
    borderRadius: 4,
    paddingHorizontal: 5,
    paddingVertical: 1,
    overflow: 'hidden',
  },
  pr: { fontSize: 12, fontWeight: '600' },
  age: { fontSize: 12, marginLeft: 'auto' },
  more: { width: TOUCH, alignItems: 'center', justifyContent: 'center' },
  moreText: { fontSize: 22, fontWeight: '700' },
});
