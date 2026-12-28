import { router, useFocusEffect, useLocalSearchParams } from 'expo-router';
import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  KeyboardAvoidingView,
  Platform,
  ScrollView,
  StyleSheet,
  Text,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  type ScrollViewInstance,
  type TextStyle,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { useSessionActions } from '../../components/sessionActions';
import { Btn, Field, Header, IconBtn, KeysRow, Note } from '../../components/ui';
import {
  BOLD,
  CONTROL_KEYS,
  fits,
  ITALIC,
  named,
  STRIKE,
  UNDERLINE,
  withCursor,
  type Line,
} from '../../lib/terminal';
import { MONO } from '../../lib/theme';
import type { KeyName, LiveReply } from '../../lib/types';
import { prefs } from '../../platform/storage';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';
import { useFollow } from '../../state/useFollow';

/** Rows asked for first, then as many more per tap, up to the server's 600. */
const FIRST_ROWS = 200;
const MAX_ROWS = 600;
const SIZE_KEY = 'hangar.termSize';
const WRAP_KEY = 'hangar.termWrap';
/** The pause between questions to a Hangar that does not hold them. */
const PAUSE_MS = 700;
/** Between two screens with news: what he types has to show as he types it. */
const BREATH_MS = 30;
const PAD = 10;
/** Characters measured at once, so the width of one is exact. */
const SAMPLE = 'M'.repeat(40);

/** The session's terminal as it is drawn, live, and what types into it. */
export default function Terminal() {
  const { id } = useLocalSearchParams<{ id: string }>();
  const { t, colors, hasLock } = useApp();
  const client = useClient();
  const live = useLive();
  const insets = useSafeAreaInsets();
  const actions = useSessionActions();
  const scroll = useRef<ScrollViewInstance>(null);
  const [rows, setRows] = useState(FIRST_ROWS);
  const [screen, setScreen] = useState<LiveReply | null>(null);
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  const [text, setText] = useState('');
  const [size, setSizeState] = useState(() => Number(prefs.get(SIZE_KEY)) || 11.5);
  const [wrap, setWrapState] = useState(() => prefs.get(WRAP_KEY) === 'yes');
  const [cell, setCell] = useState(0);
  const [area, setArea] = useState({ width: 0, height: 0 });
  const atEnd = useRef(true);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []),
  );

  const readNow = useFollow<LiveReply>(`${id} ${rows}`, {
    ask: (known, wait, signal) => client.live(id, rows, known, wait, signal),
    changed: setScreen,
    health: (failures, e) => setError(failures < 2 ? '' : e instanceof Error ? e.message : String(e)),
    pause: () => PAUSE_MS,
    breathMs: BREATH_MS,
  });

  const height = Math.round(size * 1.35);
  const mine = !!screen?.shell && hasLock;
  const fitted = useMemo(
    () => (mine ? fits(area.width - PAD * 2, area.height - PAD * 2, { width: cell, height }) : null),
    [mine, area, cell, height],
  );
  const cols = fitted?.cols;
  const tall = fitted?.rows;
  useEffect(() => {
    if (!cols || !tall) return;
    // The keyboard slides in over several layouts; only the last one counts.
    const timer = setTimeout(() => void client.fit(id, cols, tall).catch(() => {}), 250);
    return () => clearTimeout(timer);
  }, [client, id, cols, tall]);

  const setSize = (value: number) => {
    setSizeState(value);
    prefs.set(SIZE_KEY, String(value));
  };
  const setWrap = (value: boolean) => {
    setWrapState(value);
    prefs.set(WRAP_KEY, value ? 'yes' : 'no');
  };

  const send = async (what: () => Promise<unknown>) => {
    setNote('');
    atEnd.current = true;
    try {
      await what();
      return true;
    } catch (e) {
      setNote(t.keyFailed(e instanceof Error ? e.message : String(e)));
      return false;
    }
  };
  const press = (key: KeyName) => void send(() => client.key(id, key));
  const type = (raw: string) => send(() => client.type(id, raw));
  const line = async (end: string) => {
    if (await type(text + end)) setText('');
  };

  const onScroll = (event: NativeSyntheticEvent<NativeScrollEvent>) => {
    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
    atEnd.current = contentOffset.y + layoutMeasurement.height >= contentSize.height - 40;
  };

  const session = live.sessions.find((s) => s.id === id);
  const drawn = useMemo(() => {
    if (!screen) return [];
    const lines = screen.lines.slice();
    if (screen.cursor) {
      const [row, column] = screen.cursor;
      lines[row] = withCursor(lines[row] ?? [], column, screen.fg ?? '#fff', screen.bg ?? '#000');
    }
    return named(lines);
  }, [screen]);

  const back = screen?.bg ?? colors.panel;
  const look = { color: screen?.fg ?? colors.text, fontSize: size, lineHeight: height };
  const body = drawn.map((l) => <Row key={l.key} text={l.text} line={l.line} size={size} color={look.color} wrap={wrap} />);

  return (
    <KeyboardAvoidingView
      style={[styles.fill, { backgroundColor: colors.base }]}
      behavior={Platform.OS === 'ios' ? 'padding' : undefined}
    >
      <Header
        title={session?.title ?? t.terminal}
        sub={error || (!screen ? t.termReading : screen.asleep ? t.termAsleep : session?.project)}
        right={
          <>
            <Btn small label="A−" accessibilityLabel={t.termSmaller} onPress={() => setSize(Math.max(8, size - 1))} />
            <Btn small label="A+" accessibilityLabel={t.termBigger} onPress={() => setSize(Math.min(18, size + 1))} />
            <Btn small label={wrap ? t.noWrap : t.wrap} onPress={() => setWrap(!wrap)} />
            {session ? (
              <IconBtn
                icon="more"
                label={t.termActions}
                onPress={() => actions(session, { inTerminal: true, onClosed: () => router.replace('/') })}
              />
            ) : null}
          </>
        }
      />
      {/* Measured apart, off screen: the width of a character of this size. */}
      <Text
        aria-hidden
        style={[styles.text, styles.sample, look]}
        onLayout={(event) => setCell(event.nativeEvent.layout.width / SAMPLE.length)}
      >
        {SAMPLE}
      </Text>
      <ScrollView
        ref={scroll}
        style={[styles.fill, { backgroundColor: back }]}
        onScroll={onScroll}
        scrollEventThrottle={100}
        keyboardShouldPersistTaps="handled"
        onLayout={(event) => {
          const { width, height: high } = event.nativeEvent.layout;
          setArea({ width, height: high });
          if (atEnd.current) scroll.current?.scrollToEnd({ animated: false });
        }}
        onContentSizeChange={() => {
          if (atEnd.current) scroll.current?.scrollToEnd({ animated: false });
        }}
      >
        {screen && screen.lines.length >= rows && rows < MAX_ROWS ? (
          <Btn small tone="quiet" label={t.termMore} onPress={() => setRows(Math.min(MAX_ROWS, rows + FIRST_ROWS))} />
        ) : null}
        {wrap ? (
          <View style={styles.pad}>{body}</View>
        ) : (
          <ScrollView horizontal contentContainerStyle={styles.pad}>
            <View>{body}</View>
          </ScrollView>
        )}
      </ScrollView>
      <Note text={note} tone="danger" />
      {screen?.asleep ? (
        <View style={styles.wake}>
          <Btn tone="primary" label={t.actWake} onPress={() => void send(() => client.wake(id)).then(readNow)} />
        </View>
      ) : null}
      <View style={{ paddingBottom: insets.bottom }}>
        {hasLock ? (
          <View style={[styles.box, { backgroundColor: colors.panel, borderTopColor: colors.border }]}>
            <Field
              value={text}
              onChangeText={setText}
              placeholder={t.termType}
              accessibilityLabel={t.termType}
              autoComplete="off"
              spellCheck={false}
              submitBehavior="submit"
              returnKeyType="send"
              onSubmitEditing={() => void line('\n')}
              style={styles.field}
            />
            <Btn small label={t.termNoEnter} disabled={!text} onPress={() => void line('')} />
            <IconBtn icon="arrow-up" label={t.termEnter} color={colors.accent} onPress={() => void line('\n')} />
          </View>
        ) : null}
        <KeysRow
          onKey={press}
          more={
            hasLock
              ? CONTROL_KEYS.map((k) => (
                  <Btn key={k.name} small label={k.label} accessibilityLabel={k.name} onPress={() => void type(k.sends)} />
                ))
              : null
          }
        />
        {hasLock ? null : (
          <Btn small tone="quiet" label={t.termNeedsLock} onPress={() => router.push('/settings')} />
        )}
      </View>
    </KeyboardAvoidingView>
  );
}

/** One row. `text` is the row itself as a string, which is what says whether it changed. */
const Row = memo(
  function Row({ line, size, color, wrap }: { text: string; line: Line; size: number; color: string; wrap: boolean }) {
    return (
      <Text
        selectable
        style={[styles.text, wrap ? WRAPPED : WHOLE, { color, fontSize: size, lineHeight: Math.round(size * 1.35) }]}
      >
        {line.length
          ? line.map((run, i) =>
              typeof run === 'string' ? (
                run
              ) : (
                <Text key={i} style={lookOf(run[1], run[2], run[3])}>
                  {run[0]}
                </Text>
              ),
            )
          : ' '}
      </Text>
    );
  },
  (a, b) => a.text === b.text && a.size === b.size && a.color === b.color && a.wrap === b.wrap,
);

function lookOf(fg: string | null, bg: string | null, marks: number) {
  const under = marks & UNDERLINE ? 'underline' : '';
  const strike = marks & STRIKE ? 'line-through' : '';
  return {
    ...(fg ? { color: fg } : null),
    ...(bg ? { backgroundColor: bg } : null),
    ...(marks & BOLD ? { fontWeight: '700' as const } : null),
    ...(marks & ITALIC ? { fontStyle: 'italic' as const } : null),
    ...(under || strike
      ? { textDecorationLine: [under, strike].filter(Boolean).join(' ') as 'underline' | 'line-through' }
      : null),
  };
}

// In a browser, spaces are what draws a terminal's columns, so none may be folded.
const WHOLE = (Platform.OS === 'web' ? { whiteSpace: 'pre' } : null) as TextStyle | null;
const WRAPPED = (Platform.OS === 'web' ? { whiteSpace: 'pre-wrap' } : null) as TextStyle | null;

const styles = StyleSheet.create({
  fill: { flex: 1 },
  pad: { padding: PAD },
  text: { fontFamily: MONO },
  sample: { position: 'absolute', opacity: 0, top: 0, left: 0, pointerEvents: 'none' },
  wake: { padding: 10 },
  box: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 8, paddingTop: 6, borderTopWidth: 1 },
  field: { flex: 1, fontFamily: MONO, fontSize: 16 },
});
