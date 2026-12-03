import { Stack } from 'expo-router';
import { StatusBar } from 'expo-status-bar';
import { useEffect } from 'react';
import { ActivityIndicator, Platform, View } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';

import { AppProvider, useApp } from '../state/app';
import { LiveProvider } from '../state/live';
import { SheetProvider } from '../state/sheet';

function registerWorker() {
  if (Platform.OS !== 'web' || typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return;
  // Only the build Hangar serves has a worker; Metro's dev server has none to register.
  if (process.env.NODE_ENV !== 'production') return;
  navigator.serviceWorker.register('/sw.js').catch(() => {});
}

function Shell() {
  const { ready, colors, isDark, server } = useApp();
  useEffect(registerWorker, []);
  if (!ready) {
    return (
      <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', backgroundColor: colors.base }}>
        <ActivityIndicator color={colors.textSecondary} />
      </View>
    );
  }
  return (
    // A new server starts from nothing: its sessions and alerts are not the last one's.
    <LiveProvider key={server?.id ?? 'none'}>
      <SheetProvider>
        <StatusBar style={isDark ? 'light' : 'dark'} />
        <Stack
          screenOptions={{
            headerShown: false,
            contentStyle: { backgroundColor: colors.base },
            animation: Platform.OS === 'web' ? 'none' : 'default',
          }}
        />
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
