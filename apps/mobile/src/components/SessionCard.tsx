import { memo } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { age } from '../lib/format';
import type { Strings, Lang } from '../lib/i18n';
import { prColor, stateColor, type Colors } from '../lib/theme';
import type { Session } from '../lib/types';
import { Answers } from './Answers';
import { AgentsLine } from './AgentsLine';
import { Icon } from './Icon';
import { IconBtn } from './ui';

interface Props {
  session: Session;
  /** In the narrow column beside a conversation. */
  compact: boolean;
  /** Grows to show everything the session says and its pull request. */
  tall: boolean;
  selected: boolean;
  colors: Colors;
  t: Strings;
  lang: Lang;
  onOpen: (session: Session) => void;
  onMore: (session: Session) => void;
  onAnswered: () => void;
}

/** One session: what it does or needs, where it runs, its pull request, and its state. */
export const SessionCard = memo(function SessionCard(props: Props) {
  const { session, compact, tall, selected, colors, t, lang, onOpen, onMore, onAnswered } = props;
  const state = session.account ? 'needs-you' : session.state;
  const tint = session.unread && state === 'done' ? colors.accent : stateColor(colors, state);
  const place = [session.project, session.branch].filter(Boolean).join(' / ');
  const needs = state === 'needs-you';
  const question = needs ? session.question : null;
  const says = session.account ? t.chooseAccount : needs ? session.need : session.line;
  const checks = session.pr?.checks;
  return (
    <View
      style={[
        styles.card,
        needs && [styles.needs, { backgroundColor: colors.attention }],
        selected && { backgroundColor: colors.selected },
      ]}
    >
      <View style={styles.row}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={session.title}
          onPress={() => onOpen(session)}
          style={styles.body}
        >
          <View style={styles.top}>
            <View
              style={[styles.dot, session.asleep ? { borderColor: tint, borderWidth: 2 } : { backgroundColor: tint }]}
            />
            <Text
              numberOfLines={tall ? 3 : compact ? 1 : 2}
              style={[styles.name, { color: colors.text, fontSize: compact ? 14.5 : 16 }]}
            >
              {session.title}
            </Text>
            <Text style={[styles.age, { color: colors.textTertiary }]}>
              {age(session.quietMs ?? session.idleMs, lang)}
            </Text>
          </View>
          {says && !question ? (
            <Text numberOfLines={tall ? (compact ? 6 : 8) : compact ? 1 : 2} style={[styles.says, { color: needs ? colors.text : colors.textSecondary }]}>
              {says}
            </Text>
          ) : null}
          {tall && session.pr?.title ? (
            <Text numberOfLines={2} style={[styles.prTitle, { color: colors.textSecondary }]}>
              {session.pr.title}
            </Text>
          ) : null}
          <View style={[styles.tags, tall && styles.tagsTall]}>
            <Text numberOfLines={tall ? 2 : 1} style={[styles.place, { color: colors.textTertiary }]}>
              {place}
            </Text>
            {session.pr ? (
              <View style={styles.pr}>
                <Icon
                  name={checks?.failing ? 'alert' : 'pull-request'}
                  size={13}
                  color={checks?.failing ? colors.danger : prColor(colors, session.pr.state)}
                />
                <Text style={{ color: colors.textTertiary, fontSize: 12.5 }}>{'#' + session.pr.number}</Text>
              </View>
            ) : null}
            {tall && session.context ? (
              <Text style={[styles.context, { color: session.context >= 80 ? colors.needs : colors.textTertiary }]}>
                {t.contextShort(Math.round(session.context))}
              </Text>
            ) : null}
          </View>
        </Pressable>
        {compact ? null : (
          <IconBtn icon="more" label={t.options} color={colors.textTertiary} onPress={() => onMore(session)} />
        )}
      </View>
      {session.agents ? <AgentsLine agents={session.agents} session={session.id} compact={compact} /> : null}
      {question ? (
        <View style={styles.answers}>
          <Answers id={session.id} question={question} onSent={onAnswered} />
        </View>
      ) : null}
    </View>
  );
});

const styles = StyleSheet.create({
  card: { marginHorizontal: 6, marginVertical: 1, borderRadius: 14, overflow: 'hidden' },
  needs: { marginHorizontal: 10, marginVertical: 4, borderRadius: 16 },
  row: { flexDirection: 'row', alignItems: 'center' },
  body: { flex: 1, minWidth: 0, minHeight: 56, justifyContent: 'center', paddingVertical: 9, paddingHorizontal: 10, gap: 3 },
  top: { flexDirection: 'row', alignItems: 'center', gap: 9 },
  dot: { width: 10, height: 10, borderRadius: 5 },
  name: { flex: 1, fontWeight: '600' },
  age: { fontSize: 12 },
  says: { fontSize: 14, lineHeight: 19, paddingLeft: 19 },
  prTitle: { fontSize: 13, lineHeight: 18, paddingLeft: 19 },
  tags: { flexDirection: 'row', alignItems: 'center', gap: 10, paddingLeft: 19 },
  tagsTall: { flexWrap: 'wrap', rowGap: 2 },
  context: { fontSize: 12.5 },
  place: { flexShrink: 1, fontSize: 12.5 },
  pr: { flexDirection: 'row', alignItems: 'center', gap: 4 },
  answers: { paddingHorizontal: 14, paddingBottom: 14 },
});
