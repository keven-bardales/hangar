import { router, useFocusEffect, useLocalSearchParams } from 'expo-router';
import { useCallback, useMemo, useRef, useState } from 'react';
import {
  FlatList,
  KeyboardAvoidingView,
  Linking,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { useSessionActions } from '../../components/sessionActions';
import { TurnView } from '../../components/TurnView';
import { Btn, Empty, Field, Header, KeysRow, Note, Row, TOUCH } from '../../components/ui';
import { accountChoices, groupTurns, settlePending, type Pending, type TurnGroup } from '../../lib/chat';
import { prColor, stateColor } from '../../lib/theme';
import type { Chat, Command, KeyName, Session } from '../../lib/types';
import { MAX_FILE_BYTES, pickFile, pickPhoto, TooBig, type Picked } from '../../platform/attach';
import { canDictate, dictate } from '../../platform/dictation';
import { prefs } from '../../platform/storage';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';
import { usePoll } from '../../state/poll';
import { useSheet } from '../../state/sheet';

/** Turns asked for first, then 120 more per "show earlier", up to the server's 400. */
const FIRST_TURNS = 60;
const MORE_TURNS = 120;
const MAX_TURNS = 400;
/** How close to the end still counts as "at the end", so new messages scroll into view. */
const NEAR_END_PX = 120;

function newPending(id: number, text: string, imageName?: string): Pending {
  return { id, text, imageName, at: Date.now(), status: 'sending' };
}

const draftKey = (id: string) => 'hangar.draft.' + id;

interface Attachment extends Picked {
  kind: 'image' | 'file';
}

function CommandsList({ id, onPick }: { id: string; onPick: (name: string) => void }) {
  const { t, colors } = useApp();
  const client = useClient();
  const [all, setAll] = useState<Command[] | null>(null);
  const [needle, setNeedle] = useState('');
  useFocusEffect(
    useCallback(() => {
      client.commands(id).then(
        (reply) => setAll(reply.commands),
        () => setAll([]),
      );
    }, [client, id]),
  );
  const shown = (all ?? []).filter((c) => !needle || (c.name + ' ' + c.what).toLowerCase().includes(needle.toLowerCase()));
  return (
    <View style={styles.commands}>
      <View style={styles.pad}>
        <Field value={needle} onChangeText={setNeedle} placeholder={t.filter} />
      </View>
      {all === null ? <Empty busy text={t.reading} /> : null}
      <FlatList
        data={shown}
        keyExtractor={(c) => c.where + c.name}
        keyboardShouldPersistTaps="handled"
        renderItem={({ item }) => (
          <Row title={'/' + item.name} detail={item.what} marks={[item.where]} onPress={() => onPick(item.name)} />
        )}
        ListEmptyComponent={all ? <Empty text={t.noResults} /> : undefined}
        style={{ backgroundColor: colors.elevated }}
      />
    </View>
  );
}

export default function Conversation() {
  const { id } = useLocalSearchParams<{ id: string }>();
  const { t, colors, lang } = useApp();
  const client = useClient();
  const live = useLive();
  const sheet = useSheet();
  const openActions = useSessionActions();
  const insets = useSafeAreaInsets();
  const list = useRef<FlatList<TurnGroup>>(null);
  const [chat, setChat] = useState<Chat | null>(null);
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  const [turns, setTurns] = useState(FIRST_TURNS);
  const [text, setTextState] = useState(() => prefs.get(draftKey(id)) ?? '');
  const [attachment, setAttachment] = useState<Attachment | null>(null);
  const [pending, setPending] = useState<Pending[]>([]);
  const [listening, setListening] = useState<null | (() => void)>(null);
  const [nearEnd, setNearEnd] = useState(true);
  const version = useRef('');
  const turnsRef = useRef(FIRST_TURNS);
  const nearEndRef = useRef(true);
  const groupsCount = useRef(0);
  const firstDraw = useRef(true);
  const nextPending = useRef(1);

  const setText = (value: string) => {
    setTextState(value);
    prefs.set(draftKey(id), value);
  };

  useFocusEffect(
    useCallback(() => {
      live.setScreen('chat');
      live.setReading(id);
      return () => live.setReading(null);
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [id]),
  );

  const load = useCallback(async () => {
    try {
      const reply = await client.chat(id, turnsRef.current, version.current);
      setError('');
      if ('same' in reply) return;
      version.current = reply.version;
      setChat(reply);
      setPending((list) => settlePending(list, reply.turns, Date.now()));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [client, id]);

  const session = live.sessions.find((s) => s.id === id);
  usePoll(load, () => (session?.state === 'working' ? 1800 : 3000));

  const groups = useMemo(() => groupTurns(chat?.turns ?? []), [chat?.turns]);

  // A new message is read from its first line; after one of his own, the end is the place.
  const onContentSizeChange = () => {
    const count = groups.length;
    if (!count) return;
    if (firstDraw.current) {
      firstDraw.current = false;
      groupsCount.current = count;
      list.current?.scrollToEnd({ animated: false });
      return;
    }
    if (count > groupsCount.current && nearEndRef.current) {
      const first = groupsCount.current;
      const fresh = groups[first];
      if (fresh && !fresh.quiet && fresh.turns[0].who === 'agent') {
        list.current?.scrollToIndex({ index: first, viewPosition: 0, animated: true });
      } else {
        list.current?.scrollToEnd({ animated: true });
      }
    }
    groupsCount.current = count;
  };

  const onScroll = (event: NativeSyntheticEvent<NativeScrollEvent>) => {
    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
    const near = contentSize.height - contentOffset.y - layoutMeasurement.height < NEAR_END_PX;
    nearEndRef.current = near;
    if (near !== nearEnd) setNearEnd(near);
  };

  const refreshSoon = () => {
    for (const wait of [400, 1500]) setTimeout(() => void load(), wait);
  };

  const deliver = async (entry: Pending, words: string, file: Attachment | null) => {
    setPending((list) => list.map((p) => (p.id === entry.id ? { ...p, status: 'sending' } : p)));
    try {
      const reply = file
        ? file.kind === 'image'
          ? await client.image(id, file.data, file.name, words)
          : await client.upload(id, file.data, file.name, words)
        : await client.say(id, words);
      setPending((list) => list.map((p) => (p.id === entry.id ? { ...p, status: 'sent' } : p)));
      if (reply.waking) setNote(t.woke);
      refreshSoon();
    } catch (e) {
      setPending((list) => list.map((p) => (p.id === entry.id ? { ...p, status: 'failed' } : p)));
      setNote(t.sendFailed(e instanceof Error ? e.message : String(e)));
    }
  };

  const retryAt = useRef(new Map<number, { words: string; file: Attachment | null }>());

  const send = () => {
    const words = text.trim();
    if (!words && !attachment) return;
    listening?.();
    const entry = newPending(nextPending.current++, words, attachment?.name);
    retryAt.current.set(entry.id, { words, file: attachment });
    setPending((list) => [...list, entry]);
    setText('');
    setAttachment(null);
    setNote('');
    nearEndRef.current = true;
    setTimeout(() => list.current?.scrollToEnd({ animated: true }), 50);
    void deliver(entry, words, attachment);
  };

  const press = async (key: KeyName) => {
    try {
      await client.key(id, key);
      refreshSoon();
    } catch (e) {
      setNote(t.keyFailed(e instanceof Error ? e.message : String(e)));
    }
  };

  const answerAccount = async (digit: string) => {
    try {
      if (digit) await client.say(id, digit);
      else await client.key(id, 'enter');
    } catch (e) {
      setNote(t.accountFailed(e instanceof Error ? e.message : String(e)));
    }
    refreshSoon();
  };

  const takeFile = async (pick: () => Promise<Picked | null>, kind: Attachment['kind']) => {
    try {
      const found = await pick();
      if (found) setAttachment({ ...found, kind });
    } catch (e) {
      setNote(e instanceof TooBig ? t.tooBig : kind === 'image' ? t.imageFailed(String(e)) : t.uploadFailed(String(e)));
    }
  };

  const openAttach = () =>
    sheet.open({
      title: t.attachTitle,
      actions: [
        { label: t.attachPhoto, onPress: () => void takeFile(() => pickPhoto(false), 'image') },
        ...(Platform.OS !== 'web'
          ? [{ label: t.attachCamera, onPress: () => void takeFile(() => pickPhoto(true), 'image') }]
          : []),
        {
          label: t.attachFile,
          detail: Math.round(MAX_FILE_BYTES / 1024 / 1024) + ' MB',
          onPress: () => void takeFile(pickFile, 'file'),
        },
        {
          label: t.attachCommand,
          onPress: () =>
            setTimeout(
              () =>
                sheet.open({
                  title: t.commandsTitle,
                  render: (close) => (
                    <CommandsList
                      id={id}
                      onPick={(name) => {
                        close();
                        setText('/' + name + ' ' + text.replace(/^\/\S*\s*/, ''));
                      }}
                    />
                  ),
                }),
              50,
            ),
        },
        { label: t.cancel, tone: 'off', onPress: () => {} },
      ],
    });

  const toggleDictation = () => {
    if (listening) {
      listening();
      return;
    }
    const before = text ? text.replace(/\s*$/, ' ') : '';
    const stop = dictate(
      lang,
      (heard) => setText(before + heard),
      () => setListening(null),
    );
    setListening(() => stop);
  };

  const onFile = useCallback(
    (path: string, line?: number) =>
      router.push({ pathname: '/file/[id]', params: { id, path, ...(line ? { line: String(line) } : {}) } }),
    [id],
  );
  const pictureUrl = useCallback((path: string) => client.pictureUrl(id, path), [client, id]);

  const head: Session | Chat | undefined = session ?? chat ?? undefined;
  const state = head ? (head.account ? 'needs-you' : head.state) : '';
  const asking = !!(chat && chat.screen && chat.screen.trim() && !chat.asleep);
  const account = chat?.account ? accountChoices(chat.screen) : null;
  const links = chat?.links ?? session?.links ?? [];
  const pr = chat?.pr ?? session?.pr;
  const canMore = !!chat && chat.turns.length >= turns && turns < MAX_TURNS;

  return (
    <KeyboardAvoidingView
      behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      style={[styles.fill, { backgroundColor: colors.base }]}
    >
      <Header
        title={head?.title ?? ''}
        sub={
          head ? (
            <Text numberOfLines={1} style={{ fontSize: 12, color: colors.textSecondary }}>
              <Text style={{ color: stateColor(colors, state) }}>
                {head.account ? t.chooseAccount : (t.state[head.state] ?? head.state)}
              </Text>
              {' · ' + [head.project, head.branch].filter(Boolean).join(' · ')}
            </Text>
          ) : undefined
        }
        right={
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="⋯"
            style={styles.headerBtn}
            onPress={() => session && openActions(session, { inChat: true, onClosed: () => router.back() })}
          >
            <Text style={[styles.headerBtnText, { color: colors.textSecondary }]}>⋯</Text>
          </Pressable>
        }
      />
      {links.length || pr ? (
        <ScrollView horizontal showsHorizontalScrollIndicator={false} style={styles.linksRow} contentContainerStyle={styles.links}>
          {pr ? (
            <Btn small label={'PR #' + pr.number + ' · ' + pr.label} onPress={() => void Linking.openURL(pr.url)} style={{ borderColor: prColor(colors, pr.state) }} />
          ) : null}
          {links.map((link) => (
            <Btn key={link.url} small label={link.label} onPress={() => void Linking.openURL(link.url)} />
          ))}
        </ScrollView>
      ) : null}
      <FlatList
        ref={list}
        data={groups}
        keyExtractor={(g) => g.key}
        renderItem={({ item }) => (
          <TurnView group={item} colors={colors} t={t} lang={lang} pictureUrl={pictureUrl} onFile={onFile} />
        )}
        onContentSizeChange={onContentSizeChange}
        onScroll={onScroll}
        scrollEventThrottle={100}
        onScrollToIndexFailed={() => list.current?.scrollToEnd({ animated: true })}
        initialNumToRender={20}
        windowSize={11}
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={styles.list}
        ListHeaderComponent={
          canMore ? (
            <View style={styles.pad}>
              <Btn
                small
                label={t.more}
                onPress={() => {
                  setTurns(Math.min(MAX_TURNS, turns + MORE_TURNS));
                  turnsRef.current = Math.min(MAX_TURNS, turns + MORE_TURNS);
                  version.current = '';
                  nearEndRef.current = false;
                  void load();
                }}
              />
            </View>
          ) : undefined
        }
        ListEmptyComponent={
          <Empty busy={!chat && !error} text={error || (chat ? chat.note || t.noAnswerYet : t.reading)} />
        }
        ListFooterComponent={
          <View>
            {chat?.note && chat.turns.length ? <Note text={chat.note} /> : null}
            {pending.map((p) => (
              <Pressable
                key={p.id}
                accessibilityRole="button"
                disabled={p.status !== 'failed'}
                onPress={() => {
                  const again = retryAt.current.get(p.id);
                  if (again) void deliver(p, again.words, again.file);
                }}
                style={[styles.pending, { backgroundColor: colors.accentSoft, borderColor: p.status === 'failed' ? colors.danger : colors.border }]}
              >
                {p.imageName ? <Text style={{ color: colors.textSecondary, fontSize: 12 }}>📎 {p.imageName}</Text> : null}
                {p.text ? <Text style={{ color: colors.text, fontSize: 15 }}>{p.text}</Text> : null}
                <Text style={{ color: p.status === 'failed' ? colors.danger : colors.textTertiary, fontSize: 11 }}>
                  {p.status === 'sending' ? t.sending : p.status === 'sent' ? t.sent : t.failedRetry}
                </Text>
              </Pressable>
            ))}
          </View>
        }
      />
      {!nearEnd && groups.length ? (
        <Pressable
          accessibilityRole="button"
          onPress={() => list.current?.scrollToEnd({ animated: true })}
          style={[styles.toEnd, { backgroundColor: colors.elevated, borderColor: colors.border, bottom: 150 + insets.bottom }]}
        >
          <Text style={{ color: colors.accent, fontWeight: '600' }}>↓ {t.toEnd}</Text>
        </Pressable>
      ) : null}
      <Note text={note} tone={note === t.woke ? 'info' : 'danger'} />
      {account ? (
        <View style={[styles.account, { backgroundColor: colors.attention, borderColor: colors.border }]}>
          <Text style={{ color: colors.text }}>{t.accountAsk}</Text>
          <View style={styles.accountRow}>
            {(account.choices.length ? account.choices : [{ digit: '', name: account.suggested || t.suggested }]).map((c) => (
              <Btn
                key={c.digit + c.name}
                small
                tone={c.name === account.suggested ? 'primary' : 'plain'}
                label={c.name}
                onPress={() => void answerAccount(c.digit)}
              />
            ))}
          </View>
        </View>
      ) : asking ? (
        <View style={[styles.asking, { borderColor: colors.border }]}>
          <Text style={[styles.flex, { color: colors.textSecondary, fontSize: 13 }]}>{t.askingTerminal}</Text>
          <Btn small label={t.seeTerminal} onPress={() => router.push(`/terminal/${id}`)} />
        </View>
      ) : null}
      {asking || account ? <KeysRow onKey={press} /> : null}
      {attachment ? (
        <View style={[styles.attached, { borderColor: colors.border }]}>
          <Text numberOfLines={1} style={[styles.flex, { color: colors.text }]}>
            📎 {attachment.name}
          </Text>
          <Btn small tone="quiet" label="✕" accessibilityLabel={t.cancel} onPress={() => setAttachment(null)} />
        </View>
      ) : null}
      <View
        style={[
          styles.composer,
          { backgroundColor: colors.panel, borderTopColor: colors.border, paddingBottom: insets.bottom + 6 },
        ]}
      >
        <Pressable accessibilityRole="button" accessibilityLabel={t.attach} onPress={openAttach} style={styles.iconBtn}>
          <Text style={[styles.icon, { color: colors.textSecondary }]}>＋</Text>
        </Pressable>
        <TextInput
          value={text}
          onChangeText={setText}
          placeholder={t.saySomething}
          placeholderTextColor={colors.textTertiary}
          multiline
          accessibilityLabel={t.saySomething}
          style={[styles.input, { color: colors.text, backgroundColor: colors.elevated, borderColor: colors.border }]}
          onKeyPress={(event) => {
            const key = event.nativeEvent as unknown as { key: string; ctrlKey?: boolean; metaKey?: boolean; preventDefault?: () => void };
            if (key.key === 'Enter' && (key.ctrlKey || key.metaKey)) {
              (event as unknown as { preventDefault?: () => void }).preventDefault?.();
              send();
            }
          }}
        />
        {canDictate() ? (
          <Pressable accessibilityRole="button" accessibilityLabel={t.dictate} onPress={toggleDictation} style={styles.iconBtn}>
            <Text style={[styles.icon, { color: listening ? colors.danger : colors.textSecondary }]}>🎙</Text>
          </Pressable>
        ) : null}
        <Btn label={t.send} tone="primary" disabled={!text.trim() && !attachment} onPress={send} />
      </View>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  flex: { flex: 1 },
  pad: { padding: 10, alignItems: 'center' },
  list: { paddingVertical: 8 },
  headerBtn: { width: TOUCH, height: TOUCH, alignItems: 'center', justifyContent: 'center' },
  headerBtnText: { fontSize: 22, fontWeight: '700' },
  linksRow: { flexGrow: 0 },
  links: { gap: 6, padding: 6 },
  pending: { marginHorizontal: 10, marginLeft: 40, marginVertical: 4, padding: 10, borderRadius: 12, borderWidth: 1, gap: 4 },
  toEnd: {
    position: 'absolute',
    alignSelf: 'center',
    paddingHorizontal: 16,
    minHeight: 40,
    justifyContent: 'center',
    borderRadius: 20,
    borderWidth: 1,
  },
  account: { margin: 8, padding: 10, borderRadius: 8, borderWidth: 1, gap: 8 },
  accountRow: { flexDirection: 'row', flexWrap: 'wrap', gap: 6 },
  asking: { flexDirection: 'row', alignItems: 'center', gap: 8, paddingHorizontal: 10, paddingVertical: 6, borderTopWidth: 1 },
  attached: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: 12, borderTopWidth: 1 },
  composer: { flexDirection: 'row', alignItems: 'flex-end', gap: 6, paddingHorizontal: 6, paddingTop: 6, borderTopWidth: 1 },
  iconBtn: { width: TOUCH, height: TOUCH, alignItems: 'center', justifyContent: 'center' },
  icon: { fontSize: 22 },
  input: { flex: 1, minHeight: TOUCH, maxHeight: 160, borderWidth: 1, borderRadius: 8, paddingHorizontal: 10, paddingVertical: 10, fontSize: 16 },
  commands: { height: 420 },
});
