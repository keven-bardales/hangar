import { useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import type { Question } from '../lib/types';
import { useApp, useClient } from '../state/app';
import { TOUCH } from './ui';

/** Longer answers read better one under the other than cut in a row. */
const SHORT = 22;

/** An agent's numbered question with its answers as buttons. One tap answers it. */
export function Answers({ id, question, onSent }: { id: string; question: Question; onSent: () => void }) {
  const { t, colors } = useApp();
  const client = useClient();
  // What was answered, not only that something was: the next question starts unanswered.
  const asked = JSON.stringify(question);
  const [sent, setSent] = useState({ asked: '', digit: 0 });
  const [error, setError] = useState('');
  const waiting = sent.asked === asked;
  const stacked = question.options.some((option) => option.label.length > SHORT);

  const choose = async (digit: number, label: string) => {
    setSent({ asked, digit });
    setError('');
    try {
      await client.choose(id, digit, label);
    } catch (e) {
      setSent({ asked: '', digit: 0 });
      setError(e instanceof Error ? e.message : String(e));
    }
    onSent();
  };

  return (
    <View style={styles.all}>
      <Text style={[styles.text, { color: colors.text }]}>{question.text || t.asksYou}</Text>
      <View style={[styles.options, stacked && styles.stacked]}>
        {question.options.map((option, i) => {
          const first = i === 0;
          return (
            <Pressable
              key={option.digit}
              accessibilityRole="button"
              disabled={waiting}
              onPress={() => void choose(option.digit, option.label)}
              style={({ pressed }) => [
                styles.option,
                stacked && styles.wide,
                {
                  backgroundColor: first ? colors.needs : colors.elevated,
                  borderColor: first ? colors.needs : colors.border,
                  opacity: waiting ? (sent.digit === option.digit ? 0.8 : 0.35) : pressed ? 0.7 : 1,
                },
              ]}
            >
              <Text numberOfLines={3} style={[styles.label, { color: first ? colors.onNeeds : colors.text }]}>
                {option.label}
              </Text>
            </Pressable>
          );
        })}
      </View>
      {error ? <Text style={{ color: colors.danger, fontSize: 13 }}>{t.answerFailed(error)}</Text> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  all: { gap: 10 },
  text: { fontSize: 15, lineHeight: 21 },
  options: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
  stacked: { flexDirection: 'column' },
  option: { minHeight: TOUCH, justifyContent: 'center', paddingHorizontal: 16, paddingVertical: 8, borderRadius: 22, borderWidth: 1 },
  wide: { alignSelf: 'stretch' },
  label: { fontSize: 15, fontWeight: '600' },
});
