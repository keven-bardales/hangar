import { router, useFocusEffect } from 'expo-router';
import { useCallback, useMemo, useState } from 'react';
import { ScrollView, StyleSheet, Text, View } from 'react-native';

import { AskBox } from '../../components/AskBox';
import { useNewTerminal } from '../../components/sessionActions';
import { Btn, Chip, Empty, Field, Header, Row, SectionTitle } from '../../components/ui';
import { branchPrefix, chatName, slug } from '../../lib/start';
import type { FreeChat, StartReply, Worktree } from '../../lib/types';
import { prefs } from '../../platform/storage';
import { useApp, useClient } from '../../state/app';
import { setDraft } from '../../state/draft';
import { useLayout } from '../../state/layout';
import { useLive } from '../../state/live';

/** Where it runs: a repository by its path, or a free chat. */
const CHAT = 'chat';
const WHERE_KEY = 'hangar.where';

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Asking for something new: the words first, then where. The rest is worked out from them. */
export default function NewWork() {
  const { t, colors } = useApp();
  const client = useClient();
  const live = useLive();
  const layout = useLayout();
  const newTerminal = useNewTerminal();
  const [text, setText] = useState('');
  const [where, setWhereState] = useState(() => prefs.get(WHERE_KEY));
  const [existing, setExisting] = useState(false);
  const [typed, setTyped] = useState<string | null>(null);
  const [trees, setTrees] = useState<Worktree[] | null>(null);
  const [chats, setChats] = useState<FreeChat[]>([]);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      Promise.all([client.worktrees(), client.chats()]).then(
        ([found, free]) => {
          setTrees(found.worktrees);
          setChats(free.chats);
        },
        (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
      );
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [client]),
  );

  const repos = useMemo(
    () => [...new Map((trees ?? []).map((tree) => [tree.repoPath, tree.repo]))].map(([path, name]) => ({ path, name })),
    [trees],
  );
  const repo = where === CHAT ? undefined : (repos.find((r) => r.path === where) ?? repos[0]);
  const inChat = !!trees && !repo;
  const setWhere = (value: string) => {
    setWhereState(value);
    prefs.set(WHERE_KEY, value);
    setTyped(null);
  };

  const suggested = inChat ? chatName(text) : repo && slug(text) ? branchPrefix(trees ?? [], repo.path) + slug(text) : '';
  const name = (typed ?? suggested).trim();

  /** Hangar opens the session on its own time, so this waits for it to show up in the list. */
  const start = async (label: string, act: () => Promise<StartReply>, path?: string) => {
    setBusy(label);
    setError('');
    try {
      const before = new Set((await client.sessions()).sessions.map((s) => s.id));
      const reply = await act();
      for (let i = 0; i < 60; i++) {
        await wait(i < 10 ? 400 : 1000);
        const list = await client.sessions().then(
          (found) => found.sessions,
          () => [],
        );
        const made = list.find((s) => !before.has(s.id)) ?? list.find((s) => s.cwd === path);
        if (!made) continue;
        // A Hangar from before first messages leaves it in the box, one tap from sent.
        if (text.trim() && !reply.asked) setDraft(made.id, text.trim());
        await live.refresh();
        router.replace(`/session/${made.id}`);
        return;
      }
      setError(t.stillCreating);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
    setBusy('');
  };

  if (busy) {
    return (
      <View style={styles.fill}>
        <Header title={t.newAsk} />
        <Empty busy text={busy} />
      </View>
    );
  }

  const listed = (trees ?? []).filter((tree) => tree.repoPath === repo?.path);
  return (
    <View style={styles.fill}>
      <Header title={t.newAsk} />
      <ScrollView
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={[styles.body, layout.wide && styles.wide, { paddingBottom: layout.bottom + 16 }]}
      >
        <View style={layout.wide && styles.half}>
          <AskBox text={text} setText={setText} placeholder={t.newWhat} />
        </View>
        <View style={layout.wide && styles.half}>
          <SectionTitle text={t.newWhere} />
          {!trees && !error ? <Empty busy text={t.readingRepos} /> : null}
          <View style={styles.chips}>
            {repos.map((r) => (
              <Chip key={r.path} label={r.name} on={r.path === repo?.path} onPress={() => setWhere(r.path)} />
            ))}
            {trees ? <Chip label={t.newChat} on={inChat} onPress={() => setWhere(CHAT)} /> : null}
          </View>
          {trees ? (
            <View style={[styles.chips, styles.how]}>
              <Chip label={inChat ? t.newChatNew : t.newBranch} on={!existing} onPress={() => setExisting(false)} />
              <Chip label={inChat ? t.newChatOld : t.newBranchOld} on={existing} onPress={() => setExisting(true)} />
            </View>
          ) : null}
          {trees && !text.trim() ? (
            <View style={styles.chips}>
              <Btn small tone="quiet" icon="terminal" label={t.newTerminalHome} onPress={() => newTerminal()} />
            </View>
          ) : null}
          {error ? <Text style={[styles.error, { color: colors.danger }]}>{error}</Text> : null}
          {trees && !existing ? (
            <View style={styles.make}>
              <Field
                value={typed ?? suggested}
                onChangeText={setTyped}
                placeholder={inChat ? t.newChatName : t.newBranchName}
                accessibilityLabel={inChat ? t.newChatName : t.newBranchName}
              />
              <Btn
                tone="primary"
                label={t.newStart}
                disabled={!name}
                onPress={() =>
                  void start(t.creating(name), () =>
                    repo ? client.newWorktree(repo.path, name, text.trim()) : client.newChat(name, text.trim()),
                  )
                }
              />
            </View>
          ) : null}
          {existing && inChat
            ? chats.map((chat) => (
                <Row
                  key={chat.path}
                  icon="message"
                  title={chat.title}
                  marks={chat.taken ? [t.taken] : []}
                  onPress={() => void start(t.opening, () => client.openChat(chat.path), chat.path)}
                />
              ))
            : null}
          {existing && repo
            ? listed.map((tree) => (
                <Row
                  key={tree.path}
                  icon={tree.main ? 'folder' : 'code'}
                  title={tree.branch || t.noBranch}
                  detail={tree.dir}
                  marks={tree.taken ? [t.taken] : []}
                  onPress={() => void start(t.opening, () => client.openWorktree(tree.path, text.trim()), tree.path)}
                />
              ))
            : null}
          {existing && !(inChat ? chats.length : listed.length) ? <Empty text={t.listNone} /> : null}
        </View>
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  body: { paddingTop: 10 },
  wide: { flexDirection: 'row', alignItems: 'flex-start' },
  half: { flex: 1, minWidth: 0 },
  chips: { flexDirection: 'row', flexWrap: 'wrap', gap: 8, paddingHorizontal: 12 },
  how: { paddingTop: 14, paddingBottom: 12 },
  make: { gap: 10, paddingHorizontal: 12 },
  error: { fontSize: 14, paddingHorizontal: 14, paddingBottom: 10 },
});
