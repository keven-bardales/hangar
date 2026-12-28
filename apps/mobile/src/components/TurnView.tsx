import { memo, useState } from 'react';
import { Image, Linking, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import { IN_LIST, sized } from '../lib/api';
import { firstLine, pictures, stepCounts, type TurnGroup } from '../lib/chat';
import { clock } from '../lib/format';
import type { Lang, Strings } from '../lib/i18n';
import { MONO, type Colors } from '../lib/theme';
import type { Step } from '../lib/types';
import { Icon } from './Icon';
import { Markdown } from './Markdown';

interface Props {
  group: TurnGroup;
  colors: Colors;
  t: Strings;
  lang: Lang;
  pictureUrl: (path: string) => string;
  onFile: (path: string, line?: number) => void;
}

function StepRow({ step, colors, t }: { step: Step; colors: Colors; t: Strings }) {
  const [open, setOpen] = useState(false);
  const title = step.kind === 'tool' ? step.name : t.thought;
  const summary = step.kind === 'tool' ? step.summary : step.text.split('\n')[0];
  const failed = step.kind === 'tool' && step.failed;
  return (
    <Pressable accessibilityRole="button" onPress={() => setOpen(!open)} style={styles.step}>
      <Text numberOfLines={open ? undefined : 1} style={{ color: colors.textSecondary, fontSize: 13 }}>
        <Text style={{ color: failed ? colors.danger : colors.text, fontWeight: '600' }}>{title}</Text>
        {summary ? '  ' + summary : ''}
      </Text>
      {open ? (
        step.kind === 'tool' ? (
          <View style={styles.stepBody}>
            {step.input ? (
              <ScrollView horizontal style={[styles.pre, { backgroundColor: colors.panel }]}>
                <Text selectable style={[styles.mono, { color: colors.text }]}>
                  {step.input}
                </Text>
              </ScrollView>
            ) : null}
            {step.result ? (
              <ScrollView horizontal style={[styles.pre, { backgroundColor: colors.panel }]}>
                <Text selectable style={[styles.mono, { color: failed ? colors.danger : colors.textSecondary }]}>
                  {step.result}
                </Text>
              </ScrollView>
            ) : null}
          </View>
        ) : (
          <Text selectable style={[styles.thinking, { color: colors.textSecondary }]}>
            {step.text}
          </Text>
        )
      ) : null}
    </Pressable>
  );
}

function Steps({ steps, colors, t, label }: { steps: Step[]; colors: Colors; t: Strings; label?: string }) {
  const [open, setOpen] = useState(false);
  if (!steps.length) return null;
  const { tools, thoughts } = stepCounts(steps);
  const text = label ?? [tools ? t.tools(tools) : '', thoughts ? t.thoughts(thoughts) : ''].filter(Boolean).join(' · ');
  return (
    <View style={open && [styles.steps, { borderColor: colors.border }]}>
      <Pressable accessibilityRole="button" onPress={() => setOpen(!open)} style={styles.stepsHead}>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={15} color={colors.textTertiary} />
        <Text style={{ color: colors.textSecondary, fontSize: 13 }}>{text}</Text>
      </Pressable>
      {open ? steps.map((step, i) => <StepRow key={i} step={step} colors={colors} t={t} />) : null}
    </View>
  );
}

/** The background work that ended before this message. */
function Ended({ group, colors, t }: { group: TurnGroup; colors: Colors; t: Strings }) {
  if (!group.notice) return null;
  const { title, failed } = group.notice;
  return (
    <View style={styles.ended}>
      <Icon name={failed ? 'alert' : 'check'} size={14} color={failed ? colors.danger : colors.textTertiary} />
      <Text numberOfLines={1} style={[styles.asideText, { color: colors.textTertiary, fontSize: 12.5 }]}>
        {failed ? t.taskFailed(title) : t.taskEnded(title)}
      </Text>
    </View>
  );
}

/** One message, or a run of tool-only turns folded into one line. */
export const TurnView = memo(
  function TurnView({ group, colors, t, lang, pictureUrl, onFile }: Props) {
    const [open, setOpen] = useState(false);
    if (group.aside && !group.quiet) {
      return (
        <View>
          <Ended group={group} colors={colors} t={t} />
          <Pressable
            accessibilityRole="button"
            accessibilityState={{ expanded: open }}
            onPress={() => setOpen(!open)}
            style={styles.aside}
          >
            <Icon name={open ? 'chevron-down' : 'chevron-right'} size={15} color={colors.textTertiary} />
            <Text numberOfLines={open ? 1 : 2} style={[styles.asideText, { color: colors.textSecondary }]}>
              {firstLine(group.turns[0].text)}
            </Text>
          </Pressable>
          {open ? (
            <View style={styles.turn}>
              <Markdown text={group.turns[0].text} onFile={onFile} pictureUrl={pictureUrl} />
              <Steps steps={group.turns[0].steps || []} colors={colors} t={t} />
            </View>
          ) : null}
        </View>
      );
    }
    if (group.quiet) {
      const steps = group.turns.flatMap((turn) => turn.steps || []);
      return (
        <View>
          <Ended group={group} colors={colors} t={t} />
          <View style={styles.turn}>
            <Steps steps={steps} colors={colors} t={t} label={t.agentSteps(steps.length)} />
          </View>
        </View>
      );
    }
    const turn = group.turns[0];
    const mine = turn.who === 'user';
    const shots = pictures(turn.text);
    return (
      <View
        style={[
          styles.turn,
          mine && [styles.mine, { backgroundColor: colors.accentSoft }],
        ]}
      >
        <Markdown text={turn.text} onFile={onFile} pictureUrl={pictureUrl} />
        {shots.length ? (
          <ScrollView horizontal contentContainerStyle={styles.shots}>
            {shots.map((path) => (
              <Pressable key={path} accessibilityRole="imagebutton" onPress={() => void Linking.openURL(pictureUrl(path))}>
                <Image source={{ uri: sized(pictureUrl(path), IN_LIST) }} style={[styles.shot, { borderColor: colors.border }]} />
              </Pressable>
            ))}
          </ScrollView>
        ) : null}
        <Steps steps={turn.steps || []} colors={colors} t={t} />
        {mine && turn.at ? (
          <Text style={[styles.when, { color: colors.textTertiary }]}>{clock(turn.at, lang)}</Text>
        ) : null}
      </View>
    );
  },
  (a, b) => a.group.signature === b.group.signature && a.colors === b.colors,
);

const styles = StyleSheet.create({
  turn: { paddingHorizontal: 14, paddingVertical: 8, gap: 6 },
  mine: { alignSelf: 'flex-end', maxWidth: '86%', marginHorizontal: 12, marginVertical: 6, gap: 2, borderRadius: 16 },
  when: { fontSize: 11, alignSelf: 'flex-end' },
  steps: { borderLeftWidth: 2, paddingLeft: 8 },
  stepsHead: { minHeight: 40, flexDirection: 'row', alignItems: 'center', gap: 6 },
  step: { paddingHorizontal: 10, paddingVertical: 6 },
  stepBody: { gap: 4, marginTop: 4 },
  pre: { borderRadius: 6, padding: 6, maxHeight: 260 },
  mono: { fontFamily: MONO, fontSize: 12, lineHeight: 17 },
  ended: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 14, paddingTop: 6 },
  aside: { minHeight: 40, flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 14 },
  asideText: { flex: 1, minWidth: 0, fontSize: 14, lineHeight: 19 },
  thinking: { fontSize: 13, fontStyle: 'italic', marginTop: 4 },
  shots: { gap: 6 },
  shot: { width: 120, height: 120, borderRadius: 8, borderWidth: 1 },
});
