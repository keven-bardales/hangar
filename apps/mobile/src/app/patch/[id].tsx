import { router, useLocalSearchParams } from 'expo-router';
import { useEffect, useMemo, useState } from 'react';
import { FlatList, ScrollView, StyleSheet, Text, View } from 'react-native';

import { Btn, Empty, Header, Note } from '../../components/ui';
import { patchKind } from '../../lib/chat';
import { MONO } from '../../lib/theme';
import type { PatchReply } from '../../lib/types';
import { useApp, useClient } from '../../state/app';

/** One file's diff: on the branch, in a commit, or a file git does not track yet. */
export default function Patch() {
  const { id, path, sha, untracked } = useLocalSearchParams<{ id: string; path: string; sha?: string; untracked?: string }>();
  const { t, colors } = useApp();
  const client = useClient();
  const [found, setFound] = useState<PatchReply | null>(null);
  const [error, setError] = useState('');
  const [wrap, setWrap] = useState(false);

  useEffect(() => {
    client.patch(id, path, sha, untracked === '1').then(setFound, (e: unknown) =>
      setError(e instanceof Error ? e.message : String(e)),
    );
  }, [client, id, path, sha, untracked]);

  const lines = useMemo(() => (found?.patch ? found.patch.replace(/\n$/, '').split('\n') : []), [found]);
  const width = useMemo(() => Math.max(0, ...lines.map((l) => l.length)), [lines]);

  const tint = (line: string) => {
    switch (patchKind(line)) {
      case 'add':
        return { backgroundColor: colors.addedBg, color: colors.addedFg };
      case 'del':
        return { backgroundColor: colors.removedBg, color: colors.removedFg };
      case 'hunk':
        return { backgroundColor: colors.hunkBg, color: colors.accent };
      case 'meta':
        return { color: colors.textTertiary };
      default:
        return { color: colors.text };
    }
  };

  const list = (
    <FlatList
      data={lines}
      keyExtractor={(_, i) => String(i)}
      initialNumToRender={60}
      renderItem={({ item }) => (
        <Text selectable style={[styles.line, tint(item), !wrap && { minWidth: width * 7.6 + 20 }]}>
          {item || ' '}
        </Text>
      )}
      ListEmptyComponent={<Empty busy={!found && !error} text={error || (found ? found.note || t.noDiff : t.readingDiff)} />}
    />
  );

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header
        title={path.split('/').pop() ?? path}
        sub={(sha ? t.commitDiff + ' · ' + sha.slice(0, 7) : t.branchDiff) + ' · ' + path}
        right={<Btn small label={wrap ? t.noWrap : t.wrap} onPress={() => setWrap(!wrap)} />}
      />
      {found?.truncated ? <Note text={t.trimmedDiff} /> : null}
      <View style={styles.bar}>
        <Btn small label={t.code} onPress={() => router.push({ pathname: '/file/[id]', params: { id, path } })} />
      </View>
      {wrap ? (
        list
      ) : (
        <ScrollView horizontal contentContainerStyle={styles.wide}>
          {list}
        </ScrollView>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  bar: { flexDirection: 'row', padding: 6 },
  wide: { flexGrow: 1 },
  line: { fontFamily: MONO, fontSize: 12, lineHeight: 18, paddingHorizontal: 10 },
});
