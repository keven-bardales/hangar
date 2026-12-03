import { Redirect } from 'expo-router';
import { Tabs } from 'expo-router/js-tabs';
import { Text, type ColorValue } from 'react-native';

import { useApp } from '../../state/app';
import { useLive } from '../../state/live';

const ICONS: Record<string, string> = { index: '☰', notices: '🔔', new: '＋', settings: '⚙' };

export default function TabsLayout() {
  const { server, colors, t } = useApp();
  const { notices } = useLive();
  if (!server) return <Redirect href="/pair" />;
  const icon = (name: string) =>
    function TabIcon({ color }: { color: ColorValue }) {
      return <Text style={{ color, fontSize: 18 }}>{ICONS[name]}</Text>;
    };
  return (
    <Tabs
      screenOptions={{
        headerShown: false,
        tabBarActiveTintColor: colors.accent,
        tabBarInactiveTintColor: colors.textSecondary,
        tabBarStyle: { backgroundColor: colors.panel, borderTopColor: colors.border },
        tabBarLabelStyle: { fontSize: 12, fontWeight: '600' },
      }}
    >
      <Tabs.Screen name="index" options={{ title: t.tabSessions, tabBarIcon: icon('index') }} />
      <Tabs.Screen
        name="notices"
        options={{
          title: t.tabNotices,
          tabBarIcon: icon('notices'),
          tabBarBadge: notices > 0 ? notices : undefined,
        }}
      />
      <Tabs.Screen name="new" options={{ title: t.tabNew, tabBarIcon: icon('new') }} />
      <Tabs.Screen name="settings" options={{ title: t.tabSettings, tabBarIcon: icon('settings') }} />
    </Tabs>
  );
}
