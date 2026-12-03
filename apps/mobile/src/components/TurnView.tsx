import { memo, useState } from 'react';
import { Image, Linking, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import { pictures, stepCounts, type TurnGroup } from '../lib/chat';
import { clock } from '../lib/format';
import type { Lang, Strings } from '../lib/i18n';
import { MONO, type Colors } from '../lib/theme';
import type { Step } from '../lib/types';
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
    <View style={[styles.steps, { borderColor: colors.border }]}>
      <Pressable accessibilityRole="button" onPress={() => setOpen(!open)} style={styles.stepsHead}>
        <Text style={{ color: colors.textSecondary, fontSize: 13 }}>
          {open ? '▾ ' : '▸ '}
          {text}
        </Text>
      </Pressable>
      {open ? steps.map((step, i) => <StepRow key={i} step={step} colors={colors} t={t} />) : null}
    </View>
  );
}

/** One message, or a run of tool-only turns folded into one line. */
export const TurnView = memo(
  function TurnView({ group, colors, t, lang, pictureUrl, onFile }: Props) {
    if (group.quiet) {
      const steps = group.turns.flatMap((turn) => turn.steps || []);
      return (
        <View style={styles.turn}>
          <Steps steps={steps} colors={colors} t={t} label={t.agentSteps(steps.length)} />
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
          mine && [styles.mine, { backgroundColor: colors.accentSoft, borderColor: colors.border }],
        ]}
      >
        <Text style={[styles.who, { color: colors.textTertiary }]}>
          {mine ? t.you : t.agent}
          {turn.at ? ' · ' + clock(turn.at, lang) : ''}
        </Text>
        <Markdown text={turn.text} onFile={onFile} />
        {shots.length ? (
          <ScrollView horizontal contentContainerStyle={styles.shots}>
            {shots.map((path) => (
              <Pressable key={path} accessibilityRole="imagebutton" onPress={() => void Linking.openURL(pictureUrl(path))}>
                <Image source={{ uri: pictureUrl(path) }} style={[styles.shot, { borderColor: colors.border }]} />
              </Pressable>
            ))}
          </ScrollView>
        ) : null}
        <Steps steps={turn.steps || []} colors={colors} t={t} />
      </View>
    );
  },
  (a, b) => a.group.signature === b.group.signature && a.colors === b.colors,
);

const styles = StyleSheet.create({
  turn: { paddingHorizontal: 14, paddingVertical: 8, gap: 6 },
  mine: { marginHorizontal: 10, marginLeft: 40, borderRadius: 12, borderWidth: 1 },
  who: { fontSize: 11, fontWeight: '600' },
  steps: { borderWidth: 1, borderRadius: 8 },
  stepsHead: { minHeight: 36, justifyContent: 'center', paddingHorizontal: 10 },
  step: { paddingHorizontal: 10, paddingVertical: 6 },
  stepBody: { gap: 4, marginTop: 4 },
  pre: { borderRadius: 6, padding: 6, maxHeight: 260 },
  mono: { fontFamily: MONO, fontSize: 12, lineHeight: 17 },
  thinking: { fontSize: 13, fontStyle: 'italic', marginTop: 4 },
  shots: { gap: 6 },
  shot: { width: 120, height: 120, borderRadius: 8, borderWidth: 1 },
});
