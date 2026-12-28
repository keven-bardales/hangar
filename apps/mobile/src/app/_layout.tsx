import { useFonts } from 'expo-font';
import { router, Stack, usePathname } from 'expo-router';
import { StatusBar } from 'expo-status-bar';
import { useEffect, useRef } from 'react';
import { ActivityIndicator, Platform, View } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';

import { ICON_FONT } from '../components/Icon';
import { LockScreen } from '../components/LockScreen';
import { onNoticeTapped } from '../platform/push';
import { AppProvider, useApp } from '../state/app';
import { LiveProvider } from '../state/live';
import { useLayout } from '../state/layout';
import { SheetProvider } from '../state/sheet';

function registerWorker() {
  if (Platform.OS !== 'web' || typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return;
  // Only the build Hangar serves has a worker; Metro's dev server has none to register.
  if (process.env.NODE_ENV !== 'production') return;
  navigator.serviceWorker.register('/sw.js').catch(() => {});
}

function Shell() {
  const { ready, colors, isDark, server, locked } = useApp();
  const { left, right } = useLayout();
  useEffect(registerWorker, []);
  const open = useRef(false);
  const tapped = useRef('');
  useEffect(
    () =>
      onNoticeTapped((path) => {
        if (open.current) router.navigate(path as '/');
        else tapped.current = path;
      }),
    [],
  );
  const here = usePathname();
  const last = useRef('/');
  useEffect(() => {
    if (!locked) last.current = here;
  }, [here, locked]);
  // Locking takes the screens away, so unlocking goes back to the one he was on, or to the
  // session of a notice he tapped meanwhile.
  useEffect(() => {
    if (open.current && locked && last.current !== '/') tapped.current ||= last.current;
    open.current = ready && !locked;
    if (!open.current || !tapped.current) return;
    router.navigate(tapped.current as '/');
    tapped.current = '';
  }, [ready, locked]);
  // The app shows without waiting for it: the icons fill in when it arrives.
  useFonts({ [ICON_FONT]: require('../../assets/fonts/Lucide.ttf') });
  if (!ready) {
    return (
      <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.base }}>
        <ActivityIndicator color={colors.textSecondary} />
      </View>
    );
  }
  if (locked) return <LockScreen />;
  return (
    // A new server starts from nothing: its sessions and alerts are not the last one's.
    <LiveProvider key={server?.id ?? 'none'}>
      <SheetProvider>
        <StatusBar style={isDark ? 'light' : 'dark'} />
        {/* Turned, the camera and the corners take the sides of every screen alike. */}
        <View style={{ flex: 1, paddingLeft: left, paddingRight: right, backgroundColor: colors.base }}>
        <Stack
          screenOptions={{
            headerShown: false,
            contentStyle: { backgroundColor: colors.base },
            animation: Platform.OS === 'web' ? 'none' : 'default',
          }}
        />
        </View>
      </SheetProvider>
    </LiveProvider>
  );
}

export default function RootLayout() {
  return (
    <SafeAreaProvider>
      <AppProvider>
        <Shell />
      </AppProvider>
    </SafeAreaProvider>
  );
}
