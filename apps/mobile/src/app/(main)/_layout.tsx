import { Redirect, Stack } from 'expo-router';
import { Platform } from 'react-native';

import { useApp } from '../../state/app';

/** The list and what opens from it. None of it exists without a paired computer. */
export default function MainLayout() {
  const { server, colors } = useApp();
  if (!server) return <Redirect href="/pair" />;
  return (
    <Stack
      screenOptions={{
        headerShown: false,
        contentStyle: { backgroundColor: colors.base },
        animation: Platform.OS === 'web' ? 'none' : 'default',
      }}
    />
  );
}
