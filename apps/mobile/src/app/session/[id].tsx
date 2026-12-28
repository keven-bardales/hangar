import { useLocalSearchParams } from 'expo-router';

import { SessionView, TABS } from '../../components/SessionView';

export default function SessionScreen() {
  const { id, tab } = useLocalSearchParams<{ id: string; tab?: string }>();
  return <SessionView key={id} id={id} tab={TABS.find((one) => one === tab)} />;
}
