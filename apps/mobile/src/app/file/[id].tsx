import * as Clipboard from 'expo-clipboard';
import { router, useLocalSearchParams, useNavigation, usePreventRemove } from 'expo-router';
import { useEffect, useMemo, useRef, useState } from 'react';
import { FlatList, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Btn, Empty, Field, Header, Note, Row, goBack } from '../../components/ui';
import { ApiError } from '../../lib/api';
import { highlight, languageOf, type Token } from '../../lib/highlight';
import { MONO, type Colors } from '../../lib/theme';
import type { DefineReply, FileReply } from '../../lib/types';
import { prefs } from '../../platform/storage';
import { useApp, useClient } from '../../state/app';
import { useSheet } from '../../state/sheet';

/** More lines than this make a phone stutter; editing then is off, since saving would drop the rest. */
const LINE_CAP = 4000;
/** A second tap on "leave" within this time discards the edit. */
const LEAVE_ARMED_MS = 4000;
const SIZE_KEY = 'hangar.codeSize';
const WRAP_KEY = 'hangar.codeWrap';

function tokenColor(colors: Colors, kind: Token['k']): string {
  return kind ? colors.code[kind] : colors.text;
}

function Definitions({ id, name, close }: { id: string; name: string; close: () => void }) {
  const { t } = useApp();
  const client = useClient();
  const [found, setFound] = useState<DefineReply | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    client.define(id, name).then(setFound, (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  }, [client, id, name]);
  return (
    <ScrollView style={styles.sheetList}>
      {!found && !error ? <Empty busy text={t.searching} /> : null}
      {error ? <Empty text={error} /> : null}
      {found && !found.definitions.length ? <Empty text={t.noResults} /> : null}
      {(found?.definitions ?? []).map((d, i) => (
        <Row
          key={i}
          title={d.signature || d.kind}
          detail={d.path + ':' + d.line + (d.doc ? ' · ' + d.doc : '')}
          onPress={() => {
            close();
            router.push({ pathname: '/file/[id]', params: { id, path: d.path, line: String(d.line) } });
          }}
        />
      ))}
    </ScrollView>
  );
}

/** A file of the worktree: coloured, searchable, and editable when it came whole. */
export default function FileView() {
  const params = useLocalSearchParams<{ id: string; path: string; line?: string }>();
  const { id, path } = params;
  const { t, colors } = useApp();
  const client = useClient();
  const sheet = useSheet();
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  const list = useRef<FlatList<Token[]>>(null);
  const [file, setFile] = useState<FileReply | null>(null);
  const [error, setError] = useState('');
  const [size, setSizeState] = useState(() => Number(prefs.get(SIZE_KEY)) || 12);
  const [wrap, setWrapState] = useState(() => prefs.get(WRAP_KEY) === 'yes');
  const [needle, setNeedle] = useState('');
  const [finding, setFinding] = useState(false);
  const [at, setAt] = useState(0);
  const [copied, setCopied] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const [replaceWith, setReplaceWith] = useState('');
  const [note, setNoteText] = useState('');
  const [noteBad, setNoteBad] = useState(false);
  const setNote = (text: string, bad = false) => {
    setNoteText(text);
    setNoteBad(bad);
  };
  const [saving, setSaving] = useState(false);
  const leaveArmed = useRef(0);
  const target = params.line ? Number(params.line) : 0;

  useEffect(() => {
    client.file(id, path).then(
      (reply) => {
        setFile(reply);
        if (reply.error) setError(reply.error);
      },
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  }, [client, id, path]);

  const allLines = useMemo(() => (file?.text ?? '').split('\n'), [file]);
  const shownText = useMemo(() => allLines.slice(0, LINE_CAP).join('\n'), [allLines]);
  const tokens = useMemo(() => (file ? highlight(shownText, languageOf(path)) : []), [file, shownText, path]);
  const whole = !!file && allLines.length <= LINE_CAP && (file.lines === undefined || file.lines <= LINE_CAP);
  const canEdit = whole && !!file?.writable && !!file?.stamp;
  const editing = draft !== null;
  const dirty = editing && draft !== file?.text;

  const matches = useMemo(() => {
    const words = needle.trim().toLowerCase();
    if (!words) return [];
    const found: number[] = [];
    allLines.slice(0, LINE_CAP).forEach((line, i) => {
      if (line.toLowerCase().includes(words)) found.push(i);
    });
    return found;
  }, [needle, allLines]);

  useEffect(() => {
    if (target && tokens.length >= target) {
      setTimeout(() => list.current?.scrollToIndex({ index: target - 1, viewPosition: 0.3, animated: false }), 100);
    }
  }, [target, tokens.length]);

  useEffect(() => {
    if (matches.length) {
      const index = matches[Math.min(at, matches.length - 1)];
      list.current?.scrollToIndex({ index, viewPosition: 0.4, animated: true });
    }
  }, [at, matches]);

  // Leaving with unsaved changes asks twice instead of throwing the edit away.
  usePreventRemove(dirty, ({ data }) => {
    if (Date.now() < leaveArmed.current) {
      navigation.dispatch(data.action);
      return;
    }
    leaveArmed.current = Date.now() + LEAVE_ARMED_MS;
    setNote(t.leaveAgain);
  });

  const setSize = (value: number) => {
    setSizeState(value);
    prefs.set(SIZE_KEY, String(value));
  };
  const setWrap = (value: boolean) => {
    setWrapState(value);
    prefs.set(WRAP_KEY, value ? 'yes' : 'no');
  };

  const define = (name: string) =>
    sheet.open({ title: t.definitions(name), render: (close) => <Definitions id={id} name={name} close={close} /> });

  const save = async () => {
    if (!file?.stamp || draft === null) return;
    setSaving(true);
    try {
      const reply = await client.save(id, path, draft, file.stamp);
      setFile({ ...file, text: draft, stamp: reply.stamp });
      setDraft(null);
      setNote(t.saved);
    } catch (e) {
      setNote(e instanceof ApiError && e.status === 409 ? t.changedOnDisk : e instanceof Error ? e.message : String(e), true);
    } finally {
      setSaving(false);
    }
  };

  const replaceAll = () => {
    if (draft === null || !needle) return;
    const parts = draft.split(needle);
    setDraft(parts.join(replaceWith));
    setNote(t.replaced(parts.length - 1));
  };

  const current = matches.length ? matches[Math.min(at, matches.length - 1)] : -1;
  const lineHeight = size * 1.45;
  const gutter = String(tokens.length).length * size * 0.62 + 12;

  const renderLine = ({ item, index }: { item: Token[]; index: number }) => (
    <View
      style={[
        styles.line,
        index === current && { backgroundColor: colors.selected },
        index + 1 === target && { backgroundColor: colors.attention },
      ]}
    >
      <Text style={[styles.number, { color: colors.textTertiary, fontSize: size * 0.85, lineHeight, width: gutter }]}>
        {index + 1}
      </Text>
      <Text selectable style={[styles.code, { fontSize: size, lineHeight }, wrap && styles.flex]}>
        {item.length
          ? item.map((token, i) => (
              <Text
                key={i}
                style={{ color: tokenColor(colors, token.k) }}
                onPress={token.k === 'y' || token.k === 'f' ? () => define(token.t) : undefined}
              >
                {token.t}
              </Text>
            ))
          : ' '}
      </Text>
    </View>
  );

  const viewer = (
    <FlatList
      ref={list}
      data={tokens}
      keyExtractor={(_, i) => String(i)}
      renderItem={renderLine}
      initialNumToRender={80}
      windowSize={9}
      onScrollToIndexFailed={(info) =>
        setTimeout(() => list.current?.scrollToIndex({ index: info.index, viewPosition: 0.3, animated: false }), 200)
      }
      ListHeaderComponent={
        file && !whole ? <Note text={t.firstLines(LINE_CAP, file.lines ?? allLines.length)} /> : undefined
      }
      ListEmptyComponent={<Empty busy={!file && !error} text={error || t.reading} />}
      contentContainerStyle={{ paddingBottom: insets.bottom + 20 }}
    />
  );

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header
        title={file?.name ?? path.split('/').pop() ?? path}
        sub={path + (file?.lines ? ' · ' + t.fileLines(file.lines) : '')}
        onBack={goBack}
        right={
          editing ? (
            <>
              <Btn
                small
                tone="quiet"
                label={dirty ? t.leaveAsk : t.leave}
                onPress={() => {
                  if (!dirty || Date.now() < leaveArmed.current) {
                    setDraft(null);
                    setNote('');
                    return;
                  }
                  leaveArmed.current = Date.now() + LEAVE_ARMED_MS;
                  setNote(t.leaveAgain);
                }}
              />
              <Btn small tone="primary" label={saving ? t.saving : t.save} disabled={!dirty || saving} onPress={save} />
            </>
          ) : canEdit ? (
            <Btn small label={t.edit} onPress={() => setDraft(file?.text ?? '')} />
          ) : undefined
        }
      />
      <ScrollView horizontal showsHorizontalScrollIndicator={false} style={styles.toolsRow} contentContainerStyle={styles.tools}>
        <Btn small icon="search" label="" accessibilityLabel={t.findInFile} onPress={() => setFinding(!finding)} />
        {!editing ? (
          <>
            <Btn small label={wrap ? t.noWrap : t.wrap} onPress={() => setWrap(!wrap)} />
            <Btn small label="A−" onPress={() => setSize(Math.max(8, size - 1))} />
            <Btn small label="A+" onPress={() => setSize(Math.min(20, size + 1))} />
          </>
        ) : null}
        <Btn
          small
          label={copied ? t.copied : t.copy}
          onPress={async () => {
            await Clipboard.setStringAsync(draft ?? file?.text ?? '');
            setCopied(true);
            setTimeout(() => setCopied(false), 1200);
          }}
        />
      </ScrollView>
      {finding ? (
        <View style={styles.find}>
          <Field
            value={needle}
            onChangeText={(value) => {
              setNeedle(value);
              setAt(0);
            }}
            placeholder={editing ? t.replaceFind : t.findInFile}
            style={styles.flex}
            autoFocus
          />
          {editing ? (
            <>
              <Field value={replaceWith} onChangeText={setReplaceWith} placeholder={t.replaceWith} style={styles.flex} />
              <Btn small label={t.replaceAll} onPress={replaceAll} />
            </>
          ) : (
            <>
              <Text style={{ color: colors.textSecondary, minWidth: 44, textAlign: 'center' }}>
                {matches.length ? Math.min(at, matches.length - 1) + 1 + '/' + matches.length : '0'}
              </Text>
              <Btn small icon="arrow-up" label="" accessibilityLabel="↑" onPress={() => setAt((at - 1 + matches.length) % Math.max(1, matches.length))} />
              <Btn small icon="arrow-down" label="" accessibilityLabel="↓" onPress={() => setAt((at + 1) % Math.max(1, matches.length))} />
            </>
          )}
        </View>
      ) : null}
      <Note text={note} tone={noteBad ? 'danger' : 'info'} />
      {editing ? (
        <TextInput
          value={draft ?? ''}
          onChangeText={setDraft}
          multiline
          autoCapitalize="none"
          autoCorrect={false}
          spellCheck={false}
          textAlignVertical="top"
          style={[
            styles.editor,
            { color: colors.text, backgroundColor: colors.panel, fontSize: size, paddingBottom: insets.bottom + 20 },
          ]}
        />
      ) : wrap ? (
        viewer
      ) : (
        <ScrollView horizontal contentContainerStyle={styles.wide}>
          {viewer}
        </ScrollView>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  flex: { flex: 1 },
  toolsRow: { flexGrow: 0 },
  tools: { gap: 6, padding: 6 },
  find: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 6, paddingBottom: 6 },
  line: { flexDirection: 'row', paddingRight: 12 },
  number: { fontFamily: MONO, textAlign: 'right', paddingRight: 8 },
  code: { fontFamily: MONO },
  wide: { flexGrow: 1 },
  editor: { flex: 1, fontFamily: MONO, padding: 10 },
  sheetList: { maxHeight: 420 },
});
