import { router, useFocusEffect } from 'expo-router';
import { useCallback, useState } from 'react';
import { FlatList, Pressable, RefreshControl, StyleSheet, Text, View } from 'react-native';

import { Btn, Empty, Header } from '../../components/ui';
import { age } from '../../lib/format';
import { stateColor } from '../../lib/theme';
import type { NoticesReply } from '../../lib/types';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';

/** The desktop's notifications panel: the last fifty things a session did, newest first. */
export default function Notices() {
  const { t, colors, lang } = useApp();
  const client = useClient();
  const live = useLive();
  const [found, setFound] = useState<NoticesReply | null>(null);
  // Ages are counted from the moment the list was read, so drawing stays pure.
  const [readAt, setReadAt] = useState(0);
  const [error, setError] = useState('');
  const [pulling, setPulling] = useState(false);

  const load = useCallback(async () => {
    try {
      const reply = await client.notices();
      setReadAt(Date.now());
      setFound(reply);
      setError('');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [client]);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      void load();
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [load]),
  );

  const ask = async (what: 'read' | 'clear') => {
    try {
      await client.noticesDo(what);
    } catch {
      // The list read below shows what the window applied.
    }
    // The window applies it on its next tick, so read again a moment later.
    setTimeout(() => {
      void load();
      void live.refresh();
    }, 700);
  };

  const list = found?.notices ?? [];
  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header
        back={false}
        title={t.noticesTitle}
        sub={found ? (list.length ? t.noticesSummary(list.length, found.unread) : t.noticesNone) : ''}
        right={
          <>
            <Btn small label={t.noticesRead} onPress={() => ask('read')} />
            <Btn small tone="danger" label={t.noticesClear} onPress={() => ask('clear')} />
          </>
        }
      />
      <FlatList
        data={list}
        keyExtractor={(n, i) => n.session + n.atMs + ':' + i}
        refreshControl={
          <RefreshControl
            refreshing={pulling}
            onRefresh={async () => {
              setPulling(true);
              await load();
              setPulling(false);
            }}
          />
        }
        renderItem={({ item }) => {
          const tint = stateColor(colors, item.state);
          return (
            <Pressable
              accessibilityRole="button"
              onPress={() => router.push(`/session/${item.session}`)}
              style={({ pressed }) => [
                styles.card,
                {
                  backgroundColor: pressed ? colors.hover : colors.panel,
                  borderColor: colors.border,
                  borderLeftColor: tint,
                },
              ]}
            >
              <View style={styles.text}>
                <Text
                  numberOfLines={2}
                  style={[styles.summary, { color: colors.text, fontWeight: item.read ? '400' : '700' }]}
                >
                  {item.summary}
                </Text>
                <Text style={{ color: colors.textSecondary, fontSize: 13 }}>{item.project}</Text>
              </View>
              <View style={styles.right}>
                <Text style={{ color: tint, fontSize: 12, fontWeight: '700' }}>
                  {t.state[item.state] ?? item.state}
                </Text>
                <Text style={{ color: colors.textTertiary, fontSize: 12 }}>
                  {age(readAt - item.atMs, lang)}
                  {item.read ? '' : ' •'}
                </Text>
              </View>
            </Pressable>
          );
        }}
        ListEmptyComponent={<Empty busy={!found && !error} text={error || (found ? t.noticesNone : t.reading)} />}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  card: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    marginHorizontal: 10,
    marginVertical: 4,
    padding: 12,
    minHeight: 64,
    borderRadius: 10,
    borderWidth: 1,
    borderLeftWidth: 4,
  },
  text: { flex: 1, gap: 2 },
  summary: { fontSize: 15 },
  right: { alignItems: 'flex-end', gap: 4 },
});
