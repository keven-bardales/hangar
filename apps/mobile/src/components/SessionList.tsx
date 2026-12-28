import { router, useFocusEffect } from 'expo-router';
import { useCallback, useMemo, useState } from 'react';
import { FlatList, Pressable, RefreshControl, StyleSheet, Text, View } from 'react-native';

import { arranged, chips, count, DESKTOP, resolveChip, type Chip } from '../lib/filters';
import { allAtWork, lightCounts, LIGHTS, underLight, type Light } from '../lib/home';
import type { Colors } from '../lib/theme';
import type { Session } from '../lib/types';
import { prefs } from '../platform/storage';
import { useApp, useClient } from '../state/app';
import { useLayout } from '../state/layout';
import { useLive } from '../state/live';
import { useSheet } from '../state/sheet';
import { AgentsLine } from './AgentsLine';
import { ComputerRow } from './ComputerRow';
import { Icon } from './Icon';
import { useSessionActions } from './sessionActions';
import { SessionCard } from './SessionCard';
import { Btn, Empty, Field, IconBtn, SectionTitle } from './ui';

const VIEW_KEY = 'hangar.view';
const TALL_KEY = 'hangar.cards';
/** What the floating bar covers at the end of the list. */
const DOCK = 78;

type Item = Session | { title: string };

const lightColor = (colors: Colors): Record<Light, string> => ({
  need: colors.needs,
  working: colors.working,
  unread: colors.accent,
  done: colors.done,
});

/**
 * The sessions as the desktop has them, with the ones that need him answerable in place.
 * `compact` is the narrow column beside a conversation.
 */
export function SessionList({
  compact,
  selected,
  onOpen,
}: {
  compact: boolean;
  selected?: string;
  onOpen: (session: Session) => void;
}) {
  const { t, colors, lang, server } = useApp();
  const client = useClient();
  const live = useLive();
  const sheet = useSheet();
  const layout = useLayout();
  const openActions = useSessionActions();
  const [needle, setNeedle] = useState<string | null>(null);
  const [view, setViewState] = useState(() => prefs.get(VIEW_KEY));
  const [tall, setTall] = useState(() => prefs.get(TALL_KEY) !== 'short');
  const [light, setLight] = useState<Light | null>(null);
  const [pulling, setPulling] = useState(false);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('list');
      void live.refresh();
      // Only on focus; refresh is stable per client.
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []),
  );

  const all = useMemo(() => chips(live.views, live.desktop), [live.views, live.desktop]);
  const current = resolveChip(view, live.views, live.desktop);
  const chosen = all.find((c) => c.id === current) ?? all[0];
  // "Mi computadora" is always first, so the groups leave it out.
  const computer = live.computer ? live.sessions.find((s) => s.id === live.computer) : undefined;
  const others = useMemo(() => live.sessions.filter((s) => s.id !== live.computer), [live.sessions, live.computer]);
  const groups = useMemo(() => arranged(others, chosen, needle ?? ''), [others, chosen, needle]);
  const counts = useMemo(() => lightCounts(groups), [groups]);
  const items = useMemo(
    () =>
      underLight(groups, light).flatMap((group): Item[] => [
        ...(group.title ? [{ title: group.title }] : []),
        ...group.sessions,
      ]),
    [groups, light],
  );
  const nameOf = (c: Chip) => (c.id === DESKTOP ? t.viewDesktop : c.builtIn ? t.chip[c.builtIn] : (c.name ?? ''));
  const tints = lightColor(colors);
  const atWork = useMemo(() => allAtWork(live.sessions), [live.sessions]);

  const pickView = () =>
    sheet.open({
      title: t.viewTitle,
      actions: [
        ...all.map((c) => ({
          label: nameOf(c) + ' (' + count(others, c, '') + ')',
          detail: c.id === DESKTOP ? t.viewDesktopWhat : c.name ? t.viewSaved : undefined,
          icon: c.id === current ? ('check' as const) : c.id === DESKTOP ? ('terminal' as const) : ('menu' as const),
          selected: c.id === current,
          onPress: () => {
            setViewState(c.id);
            prefs.set(VIEW_KEY, c.id);
          },
        })),
        {
          label: t.cardsTall,
          detail: t.cardsTallWhat,
          icon: tall ? ('check' as const) : ('menu' as const),
          selected: tall,
          onPress: () => {
            setTall(!tall);
            prefs.set(TALL_KEY, tall ? 'short' : 'tall');
          },
        },
        // The narrow column has no room for its button.
        ...(compact ? [{ label: t.tabSettings, icon: 'sliders' as const, onPress: () => router.push('/settings') }] : []),
      ],
    });

  const more = useCallback((s: Session) => openActions(s), [openActions]);
  const refresh = live.refresh;
  const answered = useCallback(() => setTimeout(() => void refresh(), 700), [refresh]);

  const asking = live.sessions.filter((s) => s.account);
  const takeSuggested = async () => {
    await Promise.all(asking.map((s) => client.key(s.id, 'enter').catch(() => null)));
    answered();
  };

  const head = (
    <>
      {!live.online ? (
        <View style={[styles.lost, { backgroundColor: colors.removedBg }]}>
          <Text style={[styles.flex, { color: colors.text, fontSize: 14 }]}>{t.trouble[live.trouble]}</Text>
          <Btn small icon="refresh" label={t.retry} onPress={() => void live.refresh()} />
        </View>
      ) : null}
      {needle !== null ? (
        <View style={styles.search}>
          <Field
            value={needle}
            onChangeText={setNeedle}
            autoFocus
            placeholder={t.listSearch}
            accessibilityLabel={t.listSearch}
          />
        </View>
      ) : null}
      <View style={[styles.lights, { backgroundColor: colors.panel }]}>
        {LIGHTS.map((one) => (
          <Pressable
            key={one}
            accessibilityRole="button"
            accessibilityLabel={t.light[one] + ', ' + counts[one]}
            accessibilityState={{ selected: light === one }}
            onPress={() => setLight(light === one ? null : one)}
            style={[styles.light, compact && styles.lightCompact, light === one && { backgroundColor: colors.selected }]}
          >
            <View style={styles.lightCount}>
              <View style={[styles.dot, { backgroundColor: counts[one] ? tints[one] : colors.borderStrong }]} />
              <Text style={{ color: colors.text, fontSize: compact ? 14 : 16, fontWeight: '600' }}>{counts[one]}</Text>
            </View>
            {compact ? null : (
              <Text numberOfLines={1} style={{ color: colors.textSecondary, fontSize: 12 }}>
                {t.light[one]}
              </Text>
            )}
          </Pressable>
        ))}
      </View>
      {atWork ? <AgentsLine agents={atWork} compact={compact} /> : null}
      {asking.length > 1 ? (
        <View style={[styles.lost, { backgroundColor: colors.attention }]}>
          <Text style={[styles.flex, { color: colors.text, fontSize: 14 }]}>{t.accountWaiting(asking.length)}</Text>
          <Btn small label={t.accountAll} onPress={() => void takeSuggested()} />
        </View>
      ) : null}
      {needle || light ? null : computer ? (
        <SessionCard
          session={computer}
          compact={compact}
          tall={tall}
          selected={computer.id === selected}
          colors={colors}
          t={t}
          lang={lang}
          onOpen={onOpen}
          onMore={more}
          onAnswered={answered}
        />
      ) : live.computer === null ? (
        <ComputerRow compact={compact} />
      ) : null}
    </>
  );

  return (
    <View style={styles.flex}>
      <View style={[styles.top, { paddingTop: layout.top + (compact ? 0 : 4) }]}>
        <Pressable accessibilityRole="button" accessibilityLabel={t.viewTitle} onPress={pickView} style={styles.view}>
          <Text numberOfLines={1} style={[styles.viewName, compact && styles.viewCompact, { color: colors.text }]}>
            {nameOf(chosen)}
          </Text>
          <Icon name="chevron-down" size={compact ? 16 : 20} color={colors.textTertiary} />
        </Pressable>
        <IconBtn
          icon={needle === null ? 'search' : 'close'}
          label={needle === null ? t.search : t.searchClose}
          onPress={() => setNeedle(needle === null ? '' : null)}
        />
        {compact ? (
          <>
            <IconBtn icon="bell" label={t.tabNotices} badge={live.notices} onPress={() => router.push('/notices')} />
            <IconBtn icon="plus" label={t.newAsk} onPress={() => router.push('/new')} />
          </>
        ) : (
          <IconBtn icon="sliders" label={t.tabSettings} onPress={() => router.push('/settings')} />
        )}
      </View>
      {compact ? null : (
        <View style={styles.status}>
          <View
            style={[
              styles.live,
              { backgroundColor: !live.online ? colors.danger : live.loaded ? colors.working : colors.needs },
            ]}
          />
          <Text numberOfLines={1} style={{ color: colors.textSecondary, fontSize: 13 }}>
            {!live.online ? t.offline : live.loaded ? t.liveWith(server?.host ?? '') : t.connecting}
          </Text>
        </View>
      )}
      <FlatList
        data={items}
        keyExtractor={(item) => ('id' in item ? item.id : 'title:' + item.title)}
        ListHeaderComponent={head}
        keyboardShouldPersistTaps="handled"
        renderItem={({ item }) =>
          'id' in item ? (
            <SessionCard
              session={item}
              compact={compact}
              tall={tall}
              selected={item.id === selected}
              colors={colors}
              t={t}
              lang={lang}
              onOpen={onOpen}
              onMore={more}
              onAnswered={answered}
            />
          ) : (
            <SectionTitle text={item.title} />
          )
        }
        initialNumToRender={12}
        windowSize={7}
        contentContainerStyle={{ paddingBottom: layout.bottom + (compact ? 8 : DOCK) }}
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
            <Empty busy={live.online} text={live.online ? t.reading : ''} />
          ) : (
            <Empty text={others.length === 0 ? t.listEmpty : t.listNone} />
          )
        }
      />
      {compact ? null : (
        <View style={[styles.dock, { bottom: layout.bottom + 4 }]} pointerEvents="box-none">
          <Pressable
            accessibilityRole="button"
            onPress={() => router.push('/new')}
            style={({ pressed }) => [
              styles.new,
              { backgroundColor: pressed ? colors.hover : colors.elevated, borderColor: colors.border },
            ]}
          >
            <Icon name="plus" size={20} color={colors.text} />
            <Text style={{ color: colors.textSecondary, fontSize: 16 }}>{t.newAsk}</Text>
          </Pressable>
          <View style={[styles.bell, { backgroundColor: colors.elevated, borderColor: colors.border }]}>
            <IconBtn
              icon="bell"
              label={t.tabNotices}
              color={colors.text}
              badge={live.notices}
              onPress={() => router.push('/notices')}
            />
          </View>
        </View>
      )}
    </View>
  );
}

const shadow = { boxShadow: '0px 6px 20px rgba(0, 0, 0, 0.25)' };

const styles = StyleSheet.create({
  flex: { flex: 1, minWidth: 0 },
  top: { flexDirection: 'row', alignItems: 'center', paddingLeft: 14, paddingRight: 4 },
  view: { flex: 1, minWidth: 0, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 6 },
  viewName: { flexShrink: 1, fontSize: 24, fontWeight: '700', letterSpacing: -0.4 },
  viewCompact: { fontSize: 16, letterSpacing: 0 },
  status: { flexDirection: 'row', alignItems: 'center', gap: 7, paddingHorizontal: 14, paddingBottom: 6 },
  live: { width: 7, height: 7, borderRadius: 4 },
  search: { paddingHorizontal: 12, paddingTop: 6 },
  lights: { flexDirection: 'row', marginHorizontal: 12, marginTop: 8, marginBottom: 6, borderRadius: 14 },
  light: { flex: 1, minHeight: 54, alignItems: 'center', justifyContent: 'center', gap: 2, borderRadius: 14 },
  lightCompact: { minHeight: 38 },
  lightCount: { flexDirection: 'row', alignItems: 'center', gap: 7 },
  dot: { width: 9, height: 9, borderRadius: 5 },
  lost: { flexDirection: 'row', alignItems: 'center', gap: 10, margin: 12, marginBottom: 4, padding: 12, borderRadius: 14 },
  dock: { position: 'absolute', left: 12, right: 12, flexDirection: 'row', gap: 10 },
  new: {
    flex: 1,
    height: 52,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    paddingHorizontal: 18,
    borderRadius: 26,
    borderWidth: 1,
    ...shadow,
  },
  bell: { width: 52, height: 52, borderRadius: 26, borderWidth: 1, alignItems: 'center', justifyContent: 'center', ...shadow },
});
