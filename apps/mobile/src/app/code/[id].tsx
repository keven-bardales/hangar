import { router, useFocusEffect, useLocalSearchParams } from 'expo-router';
import { useCallback, useEffect, useState } from 'react';
import { FlatList, ScrollView, StyleSheet, Text, View } from 'react-native';

import { Btn, Empty, Field, Header, Row, SectionTitle, Segmented } from '../../components/ui';
import type { ChangesReply, CommitDetail, CommitsReply, FileChange, GrepReply, TreeReply } from '../../lib/types';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';
import { usePoll } from '../../state/poll';

type Tab = 'tree' | 'changes' | 'commits';

/** Two letters are too few to search a whole worktree. */
const MIN_SEARCH = 2;
const SEARCH_DELAY_MS = 350;
const CODE_POLL_MS = 10_000;

const openFile = (id: string, path: string, line?: number) =>
  router.push({ pathname: '/file/[id]', params: { id, path, ...(line ? { line: String(line) } : {}) } });

const openPatch = (id: string, file: FileChange, sha?: string) =>
  router.push({
    pathname: '/patch/[id]',
    params: { id, path: file.path, ...(sha ? { sha } : {}), ...(file.untracked ? { untracked: '1' } : {}) },
  });

function Tree({ id }: { id: string }) {
  const { t, colors } = useApp();
  const client = useClient();
  const [path, setPath] = useState('');
  // Each answer remembers what it answers, so a stale one is never drawn for a newer ask.
  const [read, setRead] = useState<{ path: string; tree: TreeReply | null; error: string } | null>(null);
  const [needle, setNeedle] = useState('');
  const [found, setFound] = useState<{ words: string; files: string[]; grep: GrepReply | null } | null>(null);
  const words = needle.trim();

  useEffect(() => {
    let alive = true;
    client.tree(id, path).then(
      (reply) => alive && setRead({ path, tree: reply, error: '' }),
      (e: unknown) => alive && setRead({ path, tree: null, error: e instanceof Error ? e.message : String(e) }),
    );
    return () => {
      alive = false;
    };
  }, [client, id, path]);

  useEffect(() => {
    if (words.length < MIN_SEARCH) return;
    let alive = true;
    const timer = setTimeout(async () => {
      const [files, grep] = await Promise.all([
        client.find(id, words).then((r) => r.files.map((f) => f.path), () => [] as string[]),
        client.grep(id, words).catch(() => null),
      ]);
      if (alive) setFound({ words, files, grep });
    }, SEARCH_DELAY_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [client, id, words]);

  const tree = read && read.path === path ? read.tree : null;
  const error = read && read.path === path ? read.error : '';
  const searching = !found || found.words !== words;

  const crumbs = path ? path.split('/') : [];
  return (
    <View style={styles.fill}>
      <View style={styles.pad}>
        <Field value={needle} onChangeText={setNeedle} placeholder={t.grep} accessibilityLabel={t.grep} />
      </View>
      {words.length >= MIN_SEARCH ? (
        <ScrollView keyboardShouldPersistTaps="handled">
          {searching ? <Empty busy text={t.searching} /> : null}
          {found && !searching ? (
            <>
              {found.files.length ? <SectionTitle text={t.files} /> : null}
              {found.files.map((file) => (
                <Row key={'f' + file} icon="file" title={file} onPress={() => openFile(id, file)} />
              ))}
              {found.grep?.hits.length ? <SectionTitle text={t.insideFiles} /> : null}
              {(found.grep?.hits ?? []).map((hit, i) => (
                <Row
                  key={'g' + i}
                  title={hit.text.trim()}
                  detail={hit.path + ':' + hit.line}
                  onPress={() => openFile(id, hit.path, hit.line)}
                />
              ))}
              {found.grep?.truncated ? <Empty text={t.moreResults(found.grep.hits.length)} /> : null}
              {found.grep?.error ? <Empty text={found.grep.error} /> : null}
              {!found.files.length && !found.grep?.hits.length ? <Empty text={t.noResults} /> : null}
            </>
          ) : null}
        </ScrollView>
      ) : (
        <>
          <ScrollView horizontal showsHorizontalScrollIndicator={false} style={styles.crumbsRow} contentContainerStyle={styles.crumbs}>
            <Btn small label={tree?.root ? tree.root.split(/[\\/]/).pop() || t.root : t.root} onPress={() => setPath('')} />
            {crumbs.map((name, i) => (
              <Btn key={i} small label={name} onPress={() => setPath(crumbs.slice(0, i + 1).join('/'))} />
            ))}
          </ScrollView>
          <FlatList
            data={tree?.entries ?? []}
            keyExtractor={(e) => e.path}
            renderItem={({ item }) => (
              <Row
                icon={item.dir ? 'folder' : 'file'}
                iconColor={item.dir ? colors.accent : undefined}
                title={item.name + (item.dir ? '/' : '')}
                dim={item.secret}
                marks={[...(item.change ? [item.change] : []), ...(item.secret ? [t.secret] : [])]}
                onPress={item.secret ? undefined : () => (item.dir ? setPath(item.path) : openFile(id, item.path))}
              />
            )}
            ListEmptyComponent={<Empty busy={!tree && !error} text={error || (tree ? t.emptyDir : t.reading)} />}
          />
        </>
      )}
    </View>
  );
}

function Changes({ id }: { id: string }) {
  const { t } = useApp();
  const client = useClient();
  const [found, setFound] = useState<ChangesReply | null>(null);
  const [error, setError] = useState('');
  usePoll(
    async () => {
      try {
        setFound(await client.changes(id));
        setError('');
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      }
    },
    () => CODE_POLL_MS,
  );
  return (
    <FlatList
      data={found?.files ?? []}
      keyExtractor={(f) => f.path}
      ListHeaderComponent={found?.branch ? <SectionTitle text={t.branchDiff + ' · ' + found.branch} /> : undefined}
      renderItem={({ item }) => (
        <Row status={item.untracked ? '?' : item.status} title={item.path} onPress={() => openPatch(id, item)} />
      )}
      ListEmptyComponent={
        <Empty busy={!found && !error} text={error || (found ? found.note || t.noChanges : t.readingDiff)} />
      }
    />
  );
}

function Commits({ id }: { id: string }) {
  const { t, colors } = useApp();
  const client = useClient();
  const [log, setLog] = useState<CommitsReply | null>(null);
  const [open, setOpen] = useState<CommitDetail | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    client.commits(id).then(setLog, (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  }, [client, id]);

  if (open) {
    return (
      <FlatList
        data={open.files}
        keyExtractor={(f) => f.path}
        ListHeaderComponent={
          <View style={styles.pad}>
            <Btn small icon="arrow-left" label={t.backToCommits} onPress={() => setOpen(null)} />
            <Text style={[styles.subject, { color: colors.text }]}>{open.subject}</Text>
            <Text style={{ color: colors.textSecondary, fontSize: 12 }}>
              {open.sha.slice(0, 7) + ' · ' + open.author + ' · ' + open.when}
            </Text>
          </View>
        }
        renderItem={({ item }) => (
          <Row status={item.status} title={item.path} onPress={() => openPatch(id, item, open.sha)} />
        )}
        ListEmptyComponent={<Empty text={t.noDiff} />}
      />
    );
  }
  return (
    <FlatList
      data={log?.commits ?? []}
      keyExtractor={(c) => c.sha}
      ListHeaderComponent={log?.branch ? <SectionTitle text={log.branch} /> : undefined}
      renderItem={({ item }) => (
        <Row
          title={item.subject}
          detail={item.short + ' · ' + item.author + ' · ' + item.when}
          onPress={() =>
            client.commit(id, item.sha).then(setOpen, (e: unknown) => setError(e instanceof Error ? e.message : String(e)))
          }
        />
      )}
      ListEmptyComponent={<Empty busy={!log && !error} text={error || (log ? t.noCommits : t.readingLog)} />}
    />
  );
}

/** The session's worktree: its files, what the branch changed, and its commits. */
export default function Code() {
  const params = useLocalSearchParams<{ id: string; tab?: string }>();
  const id = params.id;
  const { t, colors } = useApp();
  const live = useLive();
  const [tab, setTab] = useState<Tab>(params.tab === 'changes' || params.tab === 'commits' ? params.tab : 'tree');
  useFocusEffect(
    useCallback(() => {
      live.setScreen('code');
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []),
  );
  const session = live.sessions.find((s) => s.id === id);
  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header title={t.codeTitle} sub={session ? [session.title, session.branch].filter(Boolean).join(' · ') : undefined} />
      <Segmented<Tab>
        value={tab}
        onChange={setTab}
        items={[
          { id: 'tree', label: t.tabTree },
          { id: 'changes', label: t.tabChanges },
          { id: 'commits', label: t.tabCommits },
        ]}
      />
      {tab === 'tree' ? <Tree id={id} /> : tab === 'changes' ? <Changes id={id} /> : <Commits id={id} />}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  pad: { paddingHorizontal: 10, paddingBottom: 6, gap: 6 },
  crumbsRow: { flexGrow: 0 },
  crumbs: { gap: 4, paddingHorizontal: 10, paddingBottom: 6 },
  subject: { fontSize: 16, fontWeight: '600', marginTop: 6 },
});
