import { router, useFocusEffect } from 'expo-router';
import { useCallback, useMemo, useState } from 'react';
import { FlatList, RefreshControl, ScrollView, StyleSheet, Text, View } from 'react-native';

import { useSessionActions } from '../../components/sessionActions';
import { SessionCard } from '../../components/SessionCard';
import { Btn, Chip, Empty, Field, Header } from '../../components/ui';
import { chips, count, resolveChip, visible } from '../../lib/filters';
import type { Session } from '../../lib/types';
import { prefs } from '../../platform/storage';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';

const CHIP_KEY = 'hangar.view';

export default function Sessions() {
  const { t, colors, lang, server } = useApp();
  const client = useClient();
  const live = useLive();
  const openActions = useSessionActions();
  const [needle, setNeedle] = useState('');
  const [chip, setChipState] = useState(() => prefs.get(CHIP_KEY) || 'attention');
  const [pulling, setPulling] = useState(false);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('list');
      live.setReading(null);
      void live.refresh();
      // Only on focus; refresh is stable per client.
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []),
  );

  const setChip = (id: string) => {
    setChipState(id);
    prefs.set(CHIP_KEY, id);
  };

  const current = resolveChip(chip, live.views);
  const all = useMemo(() => chips(live.views), [live.views]);
  const shown = useMemo(
    () => visible(live.sessions, current, live.views, needle),
    [live.sessions, current, live.views, needle],
  );
  const asking = live.sessions.filter((s) => s.account);
  const needs = live.sessions.filter((s) => s.state === 'needs-you').length;
  const unread = live.sessions.filter((s) => s.unread).length;
  const inHand = live.sessions.filter((s) => s.inHand).length;
  const sub = !live.online
    ? t.offline
    : live.sessions.length === 0
      ? t.noSessions
      : current === 'attention'
        ? t.listInHand(inHand)
        : t.listSummary(needs, unread, live.sessions.length);

  const open = useCallback((s: Session) => router.push(`/session/${s.id}`), []);
  const more = useCallback((s: Session) => openActions(s), [openActions]);

  const takeSuggested = async () => {
    await Promise.all(asking.map((s) => client.key(s.id, 'enter').catch(() => null)));
    setTimeout(() => void live.refresh(), 600);
  };

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header
        back={false}
        title={server?.host ? 'Hangar · ' + server.host : 'Hangar'}
        sub={
          <Text numberOfLines={1} style={{ color: live.online ? colors.textSecondary : colors.danger, fontSize: 12 }}>
            {sub}
          </Text>
        }
      />
      <View style={styles.search}>
        <Field
          value={needle}
          onChangeText={setNeedle}
          placeholder={t.listSearch}
          accessibilityLabel={t.listSearch}
          clearButtonMode="while-editing"
        />
      </View>
      <View>
        <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={styles.chips}>
          {all.map((c) => (
            <Chip
              key={c.id}
              label={c.builtIn ? t.chip[c.builtIn] : (c.name ?? '')}
              count={count(live.sessions, c, needle)}
              on={c.id === current}
              onPress={() => setChip(c.id)}
            />
          ))}
        </ScrollView>
      </View>
      {asking.length ? (
        <View style={[styles.accountBar, { backgroundColor: colors.attention, borderColor: colors.border }]}>
          <Text style={[styles.accountText, { color: colors.text }]}>{t.accountWaiting(asking.length)}</Text>
          <Btn small label={t.accountAll} onPress={takeSuggested} />
        </View>
      ) : null}
      <FlatList
        data={shown}
        keyExtractor={(s) => s.id}
        renderItem={({ item }) => (
          <SessionCard
            session={item}
            attention={current === 'attention'}
            colors={colors}
            t={t}
            lang={lang}
            onOpen={open}
            onMore={more}
          />
        )}
        initialNumToRender={12}
        windowSize={7}
        contentContainerStyle={styles.list}
        refreshControl={
          <RefreshControl
            refreshing={pulling}
            onRefresh={async () => {
              setPulling(true);
              await live.refresh();
              setPulling(false);
            }}
          />
        }
        ListEmptyComponent={
          !live.loaded ? (
            <Empty busy text={t.reading} />
          ) : (
            <Empty text={live.sessions.length === 0 ? t.listEmpty : t.listNone} />
          )
        }
      />
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  search: { paddingHorizontal: 10, paddingTop: 8 },
  chips: { gap: 6, paddingHorizontal: 10, paddingVertical: 8 },
  accountBar: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    marginHorizontal: 10,
    marginBottom: 4,
    padding: 8,
    borderRadius: 8,
    borderWidth: 1,
  },
  accountText: { flex: 1, fontSize: 14 },
  list: { paddingBottom: 24 },
});
