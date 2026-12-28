import { useCallback, useEffect, useRef, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';

import { useApp } from '../state/app';
import { useLive } from '../state/live';
import { useDictation } from '../state/useDictation';
import { DictationBar } from './DictationBar';
import { Btn, Field } from './ui';

/** The box where he says what he wants done, typed or dictated. */
export function AskBox({ text, setText, placeholder }: { text: string; setText: (text: string) => void; placeholder: string }) {
  const { t, colors } = useApp();
  const live = useLive();
  const [error, setError] = useState('');
  const written = useRef('');
  useEffect(() => {
    written.current = text;
  }, [text]);
  const hearing = useDictation(live.dictation, useCallback(() => written.current, []), setText, setError);
  return (
    <>
      <Field
        value={text}
        onChangeText={setText}
        autoFocus
        multiline
        autoCapitalize="sentences"
        autoCorrect
        placeholder={placeholder}
        accessibilityLabel={placeholder}
        style={styles.words}
      />
      <DictationBar state={hearing.state} onStop={hearing.stop} onCancel={hearing.cancel} />
      {hearing.can && hearing.state === 'off' ? (
        <View style={styles.dictate}>
          <Btn icon="mic" label={t.dictate} onPress={hearing.start} />
        </View>
      ) : null}
      {error ? <Text style={[styles.error, { color: colors.danger }]}>{error}</Text> : null}
    </>
  );
}

const styles = StyleSheet.create({
  words: { minHeight: 110, marginHorizontal: 12, fontSize: 17, lineHeight: 24, textAlignVertical: 'top', paddingVertical: 12 },
  dictate: { paddingHorizontal: 12, paddingTop: 8, alignItems: 'flex-start' },
  error: { fontSize: 14, paddingHorizontal: 14, paddingTop: 8 },
});
