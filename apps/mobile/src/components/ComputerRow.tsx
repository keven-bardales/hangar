import { router } from 'expo-router';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { useApp } from '../state/app';
import { Icon } from './Icon';

/** "Mi computadora" before it was ever opened. Once open, it is a session like the others. */
export function ComputerRow({ compact }: { compact: boolean }) {
  const { t, colors } = useApp();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={t.computer}
      onPress={() => router.push('/computer')}
      style={({ pressed }) => [styles.row, { backgroundColor: pressed ? colors.hover : 'transparent' }]}
    >
      <Icon name="terminal" size={compact ? 17 : 20} color={colors.accent} />
      <View style={styles.words}>
        <Text style={{ color: colors.text, fontSize: compact ? 14.5 : 16, fontWeight: '600' }}>{t.computer}</Text>
        {compact ? null : (
          <Text numberOfLines={2} style={{ color: colors.textSecondary, fontSize: 14, lineHeight: 19 }}>
            {t.computerShort}
          </Text>
        )}
      </View>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  row: { minHeight: 50, flexDirection: 'row', alignItems: 'center', gap: 12, marginHorizontal: 6, paddingHorizontal: 10, paddingVertical: 8, borderRadius: 14 },
  words: { flex: 1, minWidth: 0, gap: 2 },
});
