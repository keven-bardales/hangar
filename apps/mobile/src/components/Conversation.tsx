import { router } from 'expo-router';
import { memo, startTransition, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  KeyboardAvoidingView,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  type ScrollViewInstance,
} from 'react-native';

import { accountChoices, groupTurns, pollDelay, settlePending, type Pending } from '../lib/chat';
import { namedLast } from '../lib/files';
import { drawnFrom, lastSaid, openingPlace, placeAt, readPlace, type Place } from '../lib/place';
import type { ChangesReply, Chat, Session, Turn } from '../lib/types';
import { prefs } from '../platform/storage';
import { useApp, useClient } from '../state/app';
import { FIRST_TURNS, heldChat, holdChat } from '../state/chats';
import { useLive } from '../state/live';
import type { Evidence } from '../state/session';
import { useFollow } from '../state/useFollow';
import { Answers } from './Answers';
import { Composer, FileName, type Attachment } from './Composer';
import { Icon } from './Icon';
import { TurnView } from './TurnView';
import { Btn, Empty, Note, Strip, TOUCH } from './ui';
import { Downloads } from './Downloads';
import { WorkCards } from './WorkCards';

/** Turns added per "show earlier", up to the server's 400. */
const MORE_TURNS = 120;
const MAX_TURNS = 400;
/** How close to the end still counts as "at the end", so new messages scroll into view. */
const NEAR_END_PX = 120;

function newPending(id: number, text: string, imageName?: string): Pending {
  return { id, text, imageName, at: Date.now(), status: 'sending' };
}

const placeKey = (id: string) => 'hangar.place.' + id;

interface Props {
  id: string;
  changes: ChangesReply | null;
  evidence: Evidence | null;
  onTab(tab: 'changes' | 'evidence'): void;
}

/** The conversation and the box to answer in. Everything else about a session is around it. */
export const Conversation = memo(function Conversation({ id, changes, evidence, onTab }: Props) {
  const { t, colors, lang } = useApp();
  const client = useClient();
  const live = useLive();
  const list = useRef<ScrollViewInstance>(null);
  // Read before, it shows at once, and Hangar is only asked what changed since.
  const [chat, setChat] = useState<Chat | null>(() => heldChat(client, id) ?? null);
  const [error, setError] = useState('');
  /** Where what he had not read starts. */
  const [freshKey, setFreshKey] = useState<string | null>(null);
  const [note, setNote] = useState('');
  const [turns, setTurns] = useState(FIRST_TURNS);
  const [pending, setPending] = useState<Pending[]>([]);
  const [nearEnd, setNearEnd] = useState(true);
  const turnsRef = useRef(FIRST_TURNS);
  const nearEndRef = useRef(true);
  const groupsCount = useRef(0);
  /** Each message's view, asked where it starts when that is needed: what is above one moves it. */
  const drawn = useRef(new Map<string, { offsetTop: number }>());
  const topOf = (key: string) => drawn.current.get(key)?.offsetTop ?? 0;
  const opened = useRef(false);
  /** What was at the top when older messages were asked for, to stay there when they arrive. */
  const keep = useRef<Place | null>(null);
  const scrolled = useRef(0);
  /** Where he was when he left, read once: scrolling to it writes it again. */
  const [saved] = useState(() => readPlace(prefs.get(placeKey(id))));
  /** Hangar has answered, so what is on screen is the conversation as it is now. */
  const settled = useRef(false);
  /** Where the screen was put when it opened. */
  const openedAt = useRef(0);
  const noted = useRef(false);
  /** The older messages are drawn after the ones he came for. */
  const [whole, setWhole] = useState(false);
  const firstTop = useRef<{ key: string; top: number } | null>(null);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const nextPending = useRef(1);

  const session = live.sessions.find((s) => s.id === id);
  const ask = useCallback(
    (known: string, wait: number, signal: AbortSignal) => client.chat(id, turnsRef.current, known, wait, signal),
    [client, id],
  );
  const markRead = (turns: Turn[]) => {
    settled.current = true;
    if (noted.current) return;
    noted.current = true;
    if (!session?.unread) return;
    setFreshKey(lastSaid(groupTurns(turns))?.key ?? null);
    live.patch(id, { unread: false });
    client.unread(id, false).catch(() => {});
  };
  const askNow = useFollow<Chat>(client.base + id + turns, {
    ask,
    known: () => (turnsRef.current === FIRST_TURNS ? (chat?.version ?? '') : ''),
    same: () => markRead(chat?.turns ?? []),
    changed: (reply) => {
      // The oldest ones leave as new ones come, which would move what he is reading.
      const slid = !!chat?.turns.length && reply.turns[0]?.at !== chat.turns[0].at;
      if (settled.current && slid && !nearEndRef.current && !keep.current) keep.current = placeNow();
      if (turnsRef.current === FIRST_TURNS) holdChat(client, reply);
      const first = !settled.current;
      markRead(reply.turns);
      if (first) settled.current = false;
      setChat(reply);
      setPending((list) => settlePending(list, reply.turns, Date.now()));
    },
    health: (failures, e) => {
      if (failures === 0) setError('');
      else if (failures > 1) setError(live.online ? (e instanceof Error ? e.message : String(e)) : t.trouble[live.trouble]);
    },
    pause: () => pollDelay('chat', live.sessions, id),
  });

  const groups = useMemo(() => groupTurns(chat?.turns ?? []), [chat?.turns]);
  const target = useMemo(() => openingPlace(groups, saved), [groups, saved]);
  const visible = useMemo(() => (whole ? groups : groups.slice(drawnFrom(groups, target))), [groups, whole, target]);
  const any = groups.length > 0;
  useEffect(() => {
    if (!any || whole) return;
    const timer = setTimeout(() => {
      const first = visible[0];
      firstTop.current = first ? { key: first.key, top: topOf(first.key) } : null;
      startTransition(() => setWhole(true));
    }, 120);
    return () => clearTimeout(timer);
  }, [any, whole, visible]);


  // It opens where he was reading, or at the first line of the last message. From then on a new
  // message is read from its first line; after one of his own, the end is the place.
  useLayoutEffect(() => {
    const count = groups.length;
    if (!count) return;
    const go = (to: { key: string; offset: number } | null, animated: boolean) => {
      if (!to) return;
      const y = Math.max(0, topOf(to.key) + to.offset);
      list.current?.scrollTo({ y, animated });
      if (!animated) scrolled.current = y;
    };
    // Until Hangar answers, what shows may be old: the answer opens it again, unless he moved.
    const opening = !opened.current || (!settled.current && Math.abs(scrolled.current - openedAt.current) < 40);
    const before = firstTop.current;
    if (opening) {
      opened.current = true;
      go(target, false);
      openedAt.current = scrolled.current;
      firstTop.current = null;
    } else if (whole && before) {
      // The older messages came in above: everything moved down by what they take.
      firstTop.current = null;
      go({ key: before.key, offset: scrolled.current - before.top }, false);
    } else if (keep.current) {
      go(keep.current, false);
      keep.current = null;
    } else if (count > groupsCount.current && nearEndRef.current) {
      const fresh = groups[groupsCount.current];
      if (!fresh.quiet && fresh.turns[0].who === 'agent') go({ key: fresh.key, offset: 0 }, true);
      else list.current?.scrollToEnd({ animated: true });
    }
    groupsCount.current = count;
  }, [groups, target, whole]);

  // After the effect above: it opens the first answer's messages as the conversation opens.
  useLayoutEffect(() => {
    if (noted.current) settled.current = true;
  }, [chat]);

  const placeNow = () => {
    const tops = new Map(groups.map((group) => [group.key, topOf(group.key)]));
    return placeAt(groups, tops, scrolled.current, nearEndRef.current);
  };

  const onScroll = (event: NativeSyntheticEvent<NativeScrollEvent>) => {
    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
    const near = contentSize.height - contentOffset.y - layoutMeasurement.height < NEAR_END_PX;
    nearEndRef.current = near;
    if (near !== nearEnd) setNearEnd(near);
    scrolled.current = contentOffset.y;
    clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => {
      const place = placeNow();
      if (place) prefs.set(placeKey(id), JSON.stringify(place));
    }, 250);
  };

  // A Hangar that holds requests tells what changed by itself; an older one has to be asked.
  const refreshSoon = () => {
    for (const wait of [400, 1500]) setTimeout(askNow, wait);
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

  const postNow = (words: string, attachment: Attachment | null) => {
    // Its light turns on now, not when the agent writes its first line.
    if (session && !session.asleep && !session.account) live.patch(id, { state: 'working' });
    const entry = newPending(nextPending.current++, words, attachment?.name);
    retryAt.current.set(entry.id, { words, file: attachment });
    setPending((list) => [...list, entry]);
    setNote('');
    nearEndRef.current = true;
    setTimeout(() => list.current?.scrollToEnd({ animated: true }), 50);
    void deliver(entry, words, attachment);
  };

  const latestPost = useRef(postNow);
  useEffect(() => {
    latestPost.current = postNow;
  });
  const post = useCallback((words: string, file: Attachment | null) => latestPost.current(words, file), []);

  const answerAccount = async (digit: string) => {
    try {
      if (digit) await client.say(id, digit);
      else await client.key(id, 'enter');
    } catch (e) {
      setNote(t.accountFailed(e instanceof Error ? e.message : String(e)));
    }
    refreshSoon();
  };

  const onFile = useCallback(
    (path: string, line?: number) =>
      router.push({ pathname: '/file/[id]', params: { id, path, ...(line ? { line: String(line) } : {}) } }),
    [id],
  );
  const pictureUrl = useCallback((path: string) => client.pictureUrl(id, path), [client, id]);

  const head: Session | Chat | undefined = session ?? chat ?? undefined;
  const account = chat?.account ? accountChoices(chat.screen) : null;
  const question = (chat ? chat.question : session?.question) ?? null;
  const asks = !!account || !!question;
  const canMore = !!chat && chat.turns.length >= turns && turns < MAX_TURNS;

  const drawnTurns = useMemo(
    () =>
      visible.map((group) => (
        <View
          key={group.key}
          ref={(node) => {
            if (node) drawn.current.set(group.key, node as unknown as { offsetTop: number });
            else drawn.current.delete(group.key);
          }}
        >
          {group.key === freshKey ? (
            <View style={styles.fresh}>
              <Text style={{ color: colors.accent, fontSize: 12, fontWeight: '600' }}>{t.fresh}</Text>
              <View style={[styles.freshLine, { backgroundColor: colors.accent }]} />
            </View>
          ) : null}
          <TurnView group={group} colors={colors} t={t} lang={lang} pictureUrl={pictureUrl} onFile={onFile} />
        </View>
      )),
    [visible, freshKey, colors, t, lang, pictureUrl, onFile],
  );

  return (
    <KeyboardAvoidingView behavior={Platform.OS === 'ios' ? 'padding' : undefined} style={styles.fill}>
      <ScrollView
        ref={list}
        onLayout={() => {
          // The keyboard took room: what he was reading at the end stays in sight.
          if (opened.current && nearEndRef.current) list.current?.scrollToEnd({ animated: false });
        }}
        onScroll={onScroll}
        scrollEventThrottle={100}
        keyboardShouldPersistTaps="handled"
        style={styles.fill}
        contentContainerStyle={styles.list}
      >
        {canMore ? (
          <View style={styles.pad}>
            <Btn
              small
              label={t.more}
              onPress={() => {
                // What is at the top now stays at the top when the older ones come in above it.
                keep.current = placeNow();
                nearEndRef.current = false;
                turnsRef.current = Math.min(MAX_TURNS, turns + MORE_TURNS);
                setTurns(turnsRef.current);
              }}
            />
          </View>
        ) : null}
        {groups.length ? null : (
          <Empty busy={!chat && !error} text={error || (chat ? chat.note || t.noAnswerYet : t.reading)} />
        )}
        {drawnTurns}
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
            style={[styles.pending, { backgroundColor: colors.accentSoft, borderColor: p.status === 'failed' ? colors.danger : 'transparent' }]}
          >
            {p.imageName ? <FileName name={p.imageName} /> : null}
            {p.text ? <Text style={{ color: colors.text, fontSize: 15 }}>{p.text}</Text> : null}
            <Text style={{ color: p.status === 'failed' ? colors.danger : colors.textTertiary, fontSize: 11 }}>
              {p.status === 'sending' ? t.sending : p.status === 'sent' ? t.sent : t.failedRetry}
            </Text>
          </Pressable>
        ))}
        {session?.state === 'working' && groups.length ? (
          <View style={styles.busy}>
            <View style={[styles.busyDot, { backgroundColor: colors.working }]} />
            <Text numberOfLines={2} style={[styles.flex, { color: colors.textSecondary, fontSize: 14 }]}>
              {session.line || t.state.working}
            </Text>
          </View>
        ) : null}
        {chat ? <WorkCards evidence={evidence} changes={changes} pr={head?.pr} onTab={onTab} /> : null}
        {chat && evidence ? <Downloads id={id} files={namedLast(evidence.downloads, chat.turns)} /> : null}
        {account ? (
          <View style={[styles.account, { backgroundColor: colors.attention }]}>
            <Text style={{ color: colors.text }}>{t.accountAsk}</Text>
            <View style={styles.accountRow}>
              {(account.choices.length ? account.choices : [{ digit: '', name: account.suggested || t.suggested }]).map((c) => (
                <Btn
                  key={c.digit + c.name}
                  tone={c.name === account.suggested ? 'primary' : 'plain'}
                  label={c.name}
                  onPress={() => void answerAccount(c.digit)}
                />
              ))}
            </View>
          </View>
        ) : question ? (
          <View style={[styles.account, { backgroundColor: colors.attention }]}>
            <Answers id={id} question={question} onSent={refreshSoon} />
          </View>
        ) : chat?.screen?.trim() && !chat.asleep ? (
          <Strip icon="terminal" label={t.seeTerminal} onPress={() => router.push(`/terminal/${id}`)} />
        ) : null}
      </ScrollView>
      {error && groups.length ? <Note text={error} tone="danger" /> : null}
      <View>
      {!nearEnd && groups.length ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={asks ? t.toQuestion : t.toEnd}
          onPress={() => list.current?.scrollToEnd({ animated: true })}
          style={[
            styles.toEnd,
            { backgroundColor: asks ? colors.needs : colors.elevated, borderColor: asks ? colors.needs : colors.border },
          ]}
        >
          <Icon name="arrow-down" color={asks ? colors.onNeeds : colors.text} />
          {asks ? <Text style={{ color: colors.onNeeds, fontWeight: '600' }}>{t.toQuestion}</Text> : null}
        </Pressable>
      ) : null}
      <Note text={note} tone={note === t.woke ? 'info' : 'danger'} />
      </View>
      <Composer id={id} session={session} dictation={live.dictation} onSend={post} onNote={setNote} />
    </KeyboardAvoidingView>
  );
});

const styles = StyleSheet.create({
  fill: { flex: 1 },
  flex: { flex: 1 },
  pad: { padding: 10, alignItems: 'center' },
  list: { paddingVertical: 6 },
  fresh: { flexDirection: 'row', alignItems: 'center', gap: 10, paddingHorizontal: 14, paddingTop: 8 },
  freshLine: { flex: 1, height: 1, opacity: 0.5 },
  busy: { flexDirection: 'row', alignItems: 'center', gap: 9, paddingHorizontal: 14, paddingVertical: 8 },
  busyDot: { width: 9, height: 9, borderRadius: 5 },
  pending: { marginHorizontal: 10, marginLeft: 40, marginVertical: 4, padding: 12, borderRadius: 16, borderWidth: 1, gap: 4 },
  toEnd: {
    position: 'absolute',
    right: 14,
    top: -54,
    minWidth: TOUCH,
    height: TOUCH,
    alignItems: 'center',
    justifyContent: 'center',
    flexDirection: 'row',
    gap: 6,
    paddingHorizontal: 11,
    borderRadius: TOUCH / 2,
    borderWidth: 1,
  },
  account: { marginHorizontal: 12, marginVertical: 6, padding: 14, borderRadius: 16, gap: 10 },
  accountRow: { flexDirection: 'row', flexWrap: 'wrap', gap: 6 },
});
