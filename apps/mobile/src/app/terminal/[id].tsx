import { useFocusEffect, useLocalSearchParams } from 'expo-router';
import { useCallback, useRef, useState } from 'react';
import {
  ScrollView,
  StyleSheet,
  Text,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  type ScrollViewInstance,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Btn, Header, KeysRow, Note } from '../../components/ui';
import { MONO } from '../../lib/theme';
import type { KeyName, ScreenReply } from '../../lib/types';
import { prefs } from '../../platform/storage';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';
import { usePoll } from '../../state/poll';

/** Rows asked for first, then 140 more per tap, up to the server's 400. */
const FIRST_ROWS = 120;
const MORE_ROWS = 140;
const MAX_ROWS = 400;
const TERMINAL_POLL_MS = 1500;
const SIZE_KEY = 'hangar.termSize';
const WRAP_KEY = 'hangar.termWrap';

/** The session's terminal as text, with the keys a prompt needs. */
export default function Terminal() {
  const { id } = useLocalSearchParams<{ id: string }>();
  const { t, colors } = useApp();
  const client = useClient();
  const live = useLive();
  const insets = useSafeAreaInsets();
  const scroll = useRef<ScrollViewInstance>(null);
  const [rows, setRows] = useState(FIRST_ROWS);
  const rowsRef = useRef(FIRST_ROWS);
  const [screen, setScreen] = useState<ScreenReply | null>(null);
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  const [size, setSizeState] = useState(() => Number(prefs.get(SIZE_KEY)) || 11.5);
  const [wrap, setWrapState] = useState(() => prefs.get(WRAP_KEY) === 'yes');
  const atEnd = useRef(true);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []),
  );

  const read = useCallback(async () => {
    try {
      const found = await client.screen(id, rowsRef.current);
      setError('');
      // Replacing identical text would throw his place away on every poll.
      setScreen((before) => (before && before.text === found.text && before.ready === found.ready ? before : found));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [client, id]);

  usePoll(read, () => TERMINAL_POLL_MS);

  const setSize = (value: number) => {
    setSizeState(value);
    prefs.set(SIZE_KEY, String(value));
  };
  const setWrap = (value: boolean) => {
    setWrapState(value);
    prefs.set(WRAP_KEY, value ? 'yes' : 'no');
  };

  const press = async (key: KeyName) => {
    try {
      await client.key(id, key);
      atEnd.current = true;
      setTimeout(() => void read(), 300);
    } catch (e) {
      setNote(t.keyFailed(e instanceof Error ? e.message : String(e)));
    }
  };

  const onScroll = (event: NativeSyntheticEvent<NativeScrollEvent>) => {
    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
    atEnd.current = contentOffset.y + layoutMeasurement.height >= contentSize.height - 40;
  };

  const session = live.sessions.find((s) => s.id === id);
  const sub = error
    ? error
    : !screen
      ? t.termReading
      : screen.asleep
        ? t.termAsleep
        : screen.ready
          ? t.termLines(rows)
          : t.termWaiting;
  const body = (
    <Text selectable style={[styles.text, { color: colors.text, fontSize: size, lineHeight: size * 1.35 }]}>
      {screen ? screen.text : t.termReading}
    </Text>
  );

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header
        title={session?.title ?? t.terminal}
        sub={sub}
        right={
          <>
            <Btn small label="A−" onPress={() => setSize(Math.max(8, size - 1))} />
            <Btn small label="A+" onPress={() => setSize(Math.min(18, size + 1))} />
          </>
        }
      />
      <View style={styles.bar}>
        <Btn small label={wrap ? t.noWrap : t.wrap} onPress={() => setWrap(!wrap)} />
        {rows < MAX_ROWS ? (
          <Btn
            small
            label={t.termMore}
            onPress={() => {
              const next = Math.min(MAX_ROWS, rows + MORE_ROWS);
              setRows(next);
              rowsRef.current = next;
              void read();
            }}
          />
        ) : null}
      </View>
      <ScrollView
        ref={scroll}
        style={[styles.fill, { backgroundColor: colors.panel }]}
        onScroll={onScroll}
        scrollEventThrottle={100}
        onContentSizeChange={() => {
          if (atEnd.current) scroll.current?.scrollToEnd({ animated: false });
        }}
      >
        {wrap ? (
          <View style={styles.pad}>{body}</View>
        ) : (
          <ScrollView horizontal contentContainerStyle={styles.pad}>
            {body}
          </ScrollView>
        )}
      </ScrollView>
      <Note text={note} tone="danger" />
      <View style={{ paddingBottom: insets.bottom }}>
        <KeysRow onKey={press} />
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  bar: { flexDirection: 'row', gap: 6, padding: 6 },
  pad: { padding: 10 },
  text: { fontFamily: MONO },
});
