import type { ReactNode } from 'react';
import { Image, Pressable, StyleSheet, Text, View } from 'react-native';

import { IN_LIST, sized } from '../lib/api';
import { totals } from '../lib/diff';
import { prColor } from '../lib/theme';
import type { ChangesReply, Pr } from '../lib/types';
import { useApp } from '../state/app';
import type { Evidence } from '../state/session';
import { Icon } from './Icon';
import { Counts } from './ui';

function Card({ label, onPress, children }: { label: string; onPress: () => void; children: ReactNode }) {
  const { colors } = useApp();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      style={({ pressed }) => [styles.card, { backgroundColor: pressed ? colors.hover : colors.panel }]}
    >
      {children}
      <Icon name="chevron-right" size={18} color={colors.textTertiary} />
    </Pressable>
  );
}

/** What the work produced, at the end of the conversation: its captures and its pull request. */
export function WorkCards({
  evidence,
  changes,
  pr,
  onTab,
}: {
  evidence: Evidence | null;
  changes: ChangesReply | null;
  pr: Pr | null | undefined;
  onTab: (tab: 'changes' | 'evidence') => void;
}) {
  const { t, colors } = useApp();
  const pictures = evidence?.items.filter((item) => item.kind === 'image') ?? [];
  const videos = evidence?.items.filter((item) => item.kind === 'video').length ?? 0;
  const files = totals(changes?.files ?? []);
  const checks = pr?.checks;
  const state = !checks
    ? ''
    : checks.failing
      ? t.checksFailing(checks.failing)
      : checks.running
        ? t.checksRunning(checks.running)
        : checks.passing
          ? t.checksPassing(checks.passing)
          : '';
  const captures = t.captures(pictures.length, videos);
  const title = pr ? 'Pull request ' + pr.number : t.filesChanged(files.files);
  return (
    <>
      {pictures.length || videos ? (
        <Card label={captures} onPress={() => onTab('evidence')}>
          {pictures[0] ? (
            <Image source={{ uri: sized(pictures[0].url, IN_LIST) }} style={[styles.shot, { backgroundColor: colors.elevated }]} />
          ) : (
            <View style={[styles.shot, styles.center, { backgroundColor: colors.elevated }]}>
              <Icon name="play" size={22} color={colors.textSecondary} />
            </View>
          )}
          <View style={styles.words}>
            <Text style={[styles.title, { color: colors.text }]}>{captures}</Text>
            <Text numberOfLines={1} style={[styles.detail, { color: colors.textSecondary }]}>
              {evidence?.items.find((item) => item.kind !== 'pdf')?.name}
            </Text>
          </View>
        </Card>
      ) : null}
      {pr || files.files ? (
        <Card label={title} onPress={() => onTab('changes')}>
          <View style={styles.words}>
            <View style={styles.line}>
              {pr ? <Icon name="pull-request" size={15} color={prColor(colors, pr.state)} /> : null}
              <Text style={[styles.title, { color: colors.text }]}>{title}</Text>
              {pr ? <Text style={[styles.detail, { color: prColor(colors, pr.state) }]}>{pr.label}</Text> : null}
            </View>
            {pr?.title ? (
              <Text numberOfLines={2} style={[styles.detail, { color: colors.text }]}>
                {pr.title}
              </Text>
            ) : null}
            <View style={styles.line}>
              <Counts added={files.added} removed={files.removed} />
              <Text numberOfLines={1} style={[styles.detail, styles.flex, { color: checks?.failing ? colors.danger : colors.textSecondary }]}>
                {[pr && files.files ? t.inFiles(files.files) : '', state].filter(Boolean).join(', ')}
              </Text>
            </View>
          </View>
        </Card>
      ) : null}
    </>
  );
}

const styles = StyleSheet.create({
  card: { flexDirection: 'row', alignItems: 'center', gap: 12, marginHorizontal: 12, marginVertical: 5, padding: 10, borderRadius: 16 },
  shot: { width: 84, height: 60, borderRadius: 9 },
  center: { alignItems: 'center', justifyContent: 'center' },
  words: { flex: 1, minWidth: 0, gap: 3, paddingHorizontal: 2 },
  line: { flexDirection: 'row', alignItems: 'center', gap: 7 },
  flex: { flex: 1, minWidth: 0 },
  title: { fontSize: 15, lineHeight: 20, fontWeight: '600' },
  detail: { fontSize: 13.5, lineHeight: 18 },
});
