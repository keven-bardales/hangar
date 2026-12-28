import { router, useFocusEffect } from 'expo-router';
import { useCallback, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { commentsMessage, type LineComment } from '../lib/diff';
import { stateColor } from '../lib/theme';
import { useKeyboardOpen } from '../platform/viewport';
import { useApp, useClient } from '../state/app';
import { draftOf, setDraft } from '../state/draft';
import { useLayout } from '../state/layout';
import { useLive } from '../state/live';
import { useChanges, useEvidence } from '../state/session';
import { AgentsLine } from './AgentsLine';
import { Changes } from './Changes';
import { Conversation } from './Conversation';
import { Details } from './Details';
import { EvidenceView } from './EvidenceView';
import type { IconName } from './Icon';
import { useSessionActions } from './sessionActions';
import { Btn, goBack, IconBtn, Note } from './ui';

export const TABS = ['chat', 'changes', 'evidence', 'details'] as const;
export type SessionTab = (typeof TABS)[number];

const ICONS: Record<SessionTab, IconName> = { chat: 'message', changes: 'diff', evidence: 'image', details: 'info' };

/**
 * One session. Upright, the conversation has the screen and the rest are tabs over it. Turned,
 * a strip of icons takes the place of the bars and the rest opens beside the conversation.
 * `embedded` is the conversation beside the list, which has neither.
 */
export function SessionView({ id, tab: first = 'chat', embedded }: { id: string; tab?: SessionTab; embedded?: boolean }) {
  const { t, colors } = useApp();
  const client = useClient();
  const live = useLive();
  const layout = useLayout();
  const keyboard = useKeyboardOpen();
  const openActions = useSessionActions();
  const [tab, setTab] = useState<SessionTab>(first);
  const [comments, setComments] = useState<LineComment[]>([]);
  const [error, setError] = useState('');
  const session = live.sessions.find((s) => s.id === id);
  // Opening the tab reads it again; so does the agent stopping.
  const again = (session?.state ?? '') + (tab === 'chat' ? '' : tab);
  const changes = useChanges(id, again);
  const evidence = useEvidence(id, again);

  const showTab = useCallback(
    (next: SessionTab) => (embedded ? router.push(`/session/${id}?tab=${next}`) : setTab(next)),
    [embedded, id],
  );

  useFocusEffect(
    useCallback(() => {
      live.setScreen('chat');
      live.setReading(id);
      return () => live.setReading(null);
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [id]),
  );

  const ask = async (words: string) => {
    setError('');
    try {
      await client.say(id, words);
      setComments([]);
      setTab('chat');
    } catch (e) {
      setError(t.sendFailed(e instanceof Error ? e.message : String(e)));
    }
  };

  const names: Record<SessionTab, string> = {
    chat: t.tabChat,
    changes: t.tabChanges,
    evidence: t.tabEvidence,
    details: t.tabDetails,
  };
  const state = session ? (session.account ? 'needs-you' : session.state) : '';
  const more = () =>
    session && openActions(session, { inChat: true, onClosed: () => (embedded ? undefined : goBack()) });

  const title = (
    <View style={[styles.title, embedded && styles.titleEmbedded]}>
      <View style={[styles.dot, { backgroundColor: stateColor(colors, state) }]} />
      <Text numberOfLines={1} style={[styles.name, { color: colors.text }]}>
        {session?.title ?? ''}
      </Text>
      <Text style={{ color: stateColor(colors, state), fontSize: 12 }}>
        {session ? (session.account ? t.chooseAccount : t.state[session.state]) : ''}
      </Text>
    </View>
  );

  const page =
    tab === 'changes' ? (
      <>
        <Changes
          id={id}
          pr={session?.pr}
          changes={changes}
          comments={comments}
          setComments={setComments}
          onAsk={(words) => void ask(words)}
        />
        {comments.length ? (
          <View style={[styles.send, { paddingBottom: layout.bottom }]}>
            <Btn
              tone="primary"
              label={t.commentsSend(comments.length)}
              onPress={() => void ask(commentsMessage(t.commentsIntro, comments))}
            />
          </View>
        ) : null}
      </>
    ) : tab === 'evidence' ? (
      <EvidenceView
        id={id}
        evidence={evidence}
        changes={changes.found}
        onComment={(name) => {
          setDraft(id, t.aboutPicture(name) + draftOf(id));
          setTab('chat');
        }}
      />
    ) : tab === 'details' ? (
      <Details session={session} />
    ) : null;

  const beside = layout.wide && !embedded;
  return (
    <View style={[styles.fill, beside && styles.row]}>
      {beside && !keyboard ? (
        <View style={[styles.rail, { borderColor: colors.border }]}>
          <IconBtn icon="arrow-left" label={t.back} onPress={goBack} />
          {TABS.map((one) => (
            <IconBtn
              key={one}
              icon={ICONS[one]}
              label={names[one]}
              on={tab === one}
              // A second tap on what is open closes it.
              onPress={() => setTab(tab === one ? 'chat' : one)}
            />
          ))}
          <View style={styles.fill} />
          <IconBtn icon="more" label={t.options} onPress={more} />
        </View>
      ) : null}
      <View style={styles.fill}>
        {beside ? (
          keyboard ? null : (
            title
          )
        ) : embedded ? (
          keyboard ? null : (
            <View style={styles.bar}>
              <View style={styles.fill}>{title}</View>
              <IconBtn icon="diff" label={names.changes} onPress={() => router.push(`/session/${id}?tab=changes`)} />
              <IconBtn icon="image" label={names.evidence} onPress={() => router.push(`/session/${id}?tab=evidence`)} />
              <IconBtn icon="expand" label={t.expand} onPress={() => router.push(`/session/${id}`)} />
            </View>
          )
        ) : (
          <View style={{ paddingTop: layout.top }}>
            {title}
            {keyboard ? null : (
              <View style={[styles.bar, { borderColor: colors.border }]}>
                <IconBtn icon="arrow-left" label={t.back} onPress={goBack} />
                {TABS.map((one) => (
                  <Pressable
                    key={one}
                    accessibilityRole="tab"
                    accessibilityState={{ selected: tab === one }}
                    onPress={() => setTab(one)}
                    style={styles.tab}
                  >
                    <Text
                      style={[
                        styles.tabName,
                        { color: tab === one ? colors.text : colors.textSecondary, fontWeight: tab === one ? '600' : '500' },
                      ]}
                    >
                      {names[one]}
                    </Text>
                    {tab === one ? <View style={[styles.under, { backgroundColor: colors.text }]} /> : null}
                  </Pressable>
                ))}
                <IconBtn icon="more" label={t.options} onPress={more} />
              </View>
            )}
          </View>
        )}
        {session?.agents && !keyboard ? <AgentsLine agents={session.agents} session={id} compact={layout.wide} /> : null}
        <Note text={error} tone="danger" />
        <View style={styles.fill}>
          <Conversation
            id={id}
            changes={changes.found}
            evidence={evidence.found}
            onTab={showTab}
          />
          {/* Over it and not in its place: the conversation keeps where he was reading. */}
          {page && !beside ? <View style={[StyleSheet.absoluteFill, { backgroundColor: colors.base }]}>{page}</View> : null}
        </View>
      </View>
      {page && beside && !keyboard ? <View style={[styles.pane, { borderColor: colors.border }]}>{page}</View> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1, minWidth: 0 },
  row: { flexDirection: 'row' },
  rail: { width: 52, alignItems: 'center', paddingVertical: 4, borderRightWidth: StyleSheet.hairlineWidth },
  pane: { flex: 1, minWidth: 0, borderLeftWidth: StyleSheet.hairlineWidth },
  title: { height: 22, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 7, paddingHorizontal: 14 },
  titleEmbedded: { justifyContent: 'flex-start' },
  dot: { width: 8, height: 8, borderRadius: 4 },
  name: { flexShrink: 1, fontSize: 13, fontWeight: '600' },
  bar: { height: 42, flexDirection: 'row', alignItems: 'center', borderBottomWidth: StyleSheet.hairlineWidth },
  tab: { flex: 1, height: 42, alignItems: 'center', justifyContent: 'center' },
  tabName: { fontSize: 14 },
  under: { position: 'absolute', bottom: 0, height: 2, width: 34, borderRadius: 1 },
  send: { paddingHorizontal: 12, paddingTop: 8 },
});
