import { router, useFocusEffect } from 'expo-router';
import { useCallback, useMemo, useState } from 'react';
import { FlatList, StyleSheet, View } from 'react-native';

import { Empty, Field, Header, Row, SectionTitle, Segmented } from '../../components/ui';
import { newest } from '../../lib/filters';
import type { FreeChat, Session, Worktree } from '../../lib/types';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';

type Mode = 'open' | 'branch' | 'chat';

type Item =
  | { kind: 'head'; key: string; title: string }
  | { kind: 'tree'; key: string; tree: Worktree }
  | { kind: 'repo'; key: string; name: string; path: string }
  | { kind: 'chat'; key: string; chat: FreeChat }
  | { kind: 'newChat'; key: string; name: string }
  | { kind: 'hint'; key: string; text: string };

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Starting work: a session on a worktree, a worktree on a new branch, or a free chat. */
export default function NewWork() {
  const { t, colors } = useApp();
  const client = useClient();
  const live = useLive();
  const [mode, setMode] = useState<Mode>('open');
  const [text, setText] = useState('');
  const [trees, setTrees] = useState<Worktree[] | null>(null);
  const [chats, setChats] = useState<FreeChat[]>([]);
  const [status, setStatusText] = useState('');
  const [busy, setBusy] = useState(false);
  const setStatus = (text: string, working = false) => {
    setStatusText(text);
    setBusy(working);
  };

  const load = useCallback(async () => {
    try {
      const [found, free] = await Promise.all([client.worktrees(), client.chats()]);
      setTrees(found.worktrees);
      setChats(free.chats);
      setStatus('');
    } catch (e) {
      setStatus(e instanceof Error ? e.message : String(e));
    }
  }, [client]);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      setStatus('');
      void load();
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [load]),
  );

  const repos = useMemo(() => {
    const seen = new Map<string, string>();
    for (const tree of trees ?? []) if (!seen.has(tree.repoPath)) seen.set(tree.repoPath, tree.repo);
    return [...seen].map(([path, name]) => ({ path, name }));
  }, [trees]);

  /** The window opens the session on its own tick, so this waits for it to show up. */
  const follow = async (path: string | null, tries: number, every: number) => {
    const before = (await client.sessions().catch(() => null))?.sessions.length ?? 0;
    for (let i = 0; i < tries; i++) {
      await wait(every);
      let list: Session[];
      try {
        list = (await client.sessions()).sessions;
      } catch {
        continue;
      }
      const fresh = path ? list.find((s) => s.cwd === path) : undefined;
      const target = fresh ?? (list.length > before ? newest(list) : undefined);
      if (target) {
        void live.refresh();
        setStatus('');
        router.push(`/session/${target.id}`);
        return;
      }
    }
    setStatus(t.stillCreating);
  };

  const run = async (label: string, act: () => Promise<unknown>, path: string | null, slow: boolean) => {
    setStatus(label, true);
    try {
      await act();
      await follow(path, slow ? 60 : 20, slow ? 1000 : 500);
    } catch (e) {
      setStatus(e instanceof Error ? e.message : String(e));
    }
  };

  const needle = text.trim().toLowerCase();
  const items: Item[] = [];
  if (mode === 'open') {
    let repo = '';
    for (const tree of trees ?? []) {
      if (needle && !(tree.repo + ' ' + tree.dir + ' ' + tree.branch).toLowerCase().includes(needle)) continue;
      if (tree.repo !== repo) {
        repo = tree.repo;
        items.push({ kind: 'head', key: 'h' + repo, title: repo });
      }
      items.push({ kind: 'tree', key: tree.path, tree });
    }
    if (trees && !items.length) items.push({ kind: 'hint', key: 'none', text: t.listNone });
  } else if (mode === 'branch') {
    for (const repo of repos) items.push({ kind: 'repo', key: repo.path, ...repo });
    items.push({ kind: 'hint', key: 'hint', text: text.trim() ? t.newBranchWhere(text.trim()) : t.newBranchHint });
  } else {
    if (text.trim()) items.push({ kind: 'newChat', key: 'new', name: text.trim() });
    for (const chat of chats) {
      if (!needle || chat.title.toLowerCase().includes(needle)) items.push({ kind: 'chat', key: chat.path, chat });
    }
    if (!items.length) items.push({ kind: 'hint', key: 'hint', text: t.newChatHint });
  }

  const sub =
    mode === 'open'
      ? t.newTrees(trees?.length ?? 0, repos.length)
      : mode === 'branch'
        ? t.newBranchSub
        : t.newChatsSub(chats.length);

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header back={false} title={t.newTitle} sub={sub} />
      <Segmented<Mode>
        value={mode}
        onChange={(m) => {
          setMode(m);
          setText('');
        }}
        items={[
          { id: 'open', label: t.newOpen },
          { id: 'branch', label: t.newBranch },
          { id: 'chat', label: t.newChat },
        ]}
      />
      <View style={styles.find}>
        <Field
          value={text}
          onChangeText={setText}
          placeholder={mode === 'open' ? t.newFilter : mode === 'branch' ? t.newBranchName : t.newChatName}
        />
      </View>
      {status ? <Empty busy={busy} text={status} /> : null}
      {!trees && !status ? <Empty busy text={t.readingRepos} /> : null}
      <FlatList
        data={status ? [] : items}
        keyExtractor={(item) => item.kind + item.key}
        keyboardShouldPersistTaps="handled"
        renderItem={({ item }) => {
          switch (item.kind) {
            case 'head':
              return <SectionTitle text={item.title} />;
            case 'hint':
              return <Empty text={item.text} />;
            case 'tree':
              return (
                <Row
                  icon={item.tree.main ? '★' : '▸'}
                  title={item.tree.dir}
                  detail={item.tree.branch || t.noBranch}
                  marks={item.tree.taken ? [t.taken] : []}
                  onPress={() =>
                    run(t.opening, () => client.openWorktree(item.tree.path), item.tree.path, false)
                  }
                />
              );
            case 'repo':
              return (
                <Row
                  icon="+"
                  title={item.name}
                  marks={text.trim() ? [t.create] : []}
                  onPress={
                    text.trim()
                      ? () => run(t.creating(text.trim()), () => client.newWorktree(item.path, text.trim()), null, true)
                      : undefined
                  }
                />
              );
            case 'newChat':
              return (
                <Row
                  icon="+"
                  title={t.newChatCreate(item.name)}
                  marks={[t.create]}
                  onPress={() => run(t.creating(item.name), () => client.newChat(item.name), null, true)}
                />
              );
            case 'chat':
              return (
                <Row
                  icon="▸"
                  title={item.chat.title}
                  marks={item.chat.taken ? [t.taken] : []}
                  onPress={() =>
                    run(t.opening, () => client.openChat(item.chat.path), item.chat.path, false)
                  }
                />
              );
          }
        }}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  find: { paddingHorizontal: 10, paddingBottom: 4 },
});
