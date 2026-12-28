import { createContext, useContext, useState, type ReactNode } from 'react';
import { KeyboardAvoidingView, Modal, Platform, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Icon, type IconName } from '../components/Icon';
import { useApp } from './app';

export interface SheetAction {
  label: string;
  detail?: string;
  onPress?: () => void;
  tone?: 'plain' | 'danger' | 'off';
  icon?: IconName;
  /** What a screen reader says of a choice among several. */
  selected?: boolean;
}

type Content =
  | { title: string; actions: SheetAction[] }
  | { title: string; render: (close: () => void) => ReactNode };

interface Sheet {
  open(content: Content): void;
  close(): void;
}

const Ctx = createContext<Sheet | null>(null);

/**
 * One bottom sheet for the whole app: what the desktop does with a keystroke becomes a list of
 * thumb-sized actions, and a sheet can also hold a small form or a filtered list.
 */
export function SheetProvider({ children }: { children: ReactNode }) {
  const { colors } = useApp();
  const insets = useSafeAreaInsets();
  const [content, setContent] = useState<Content | null>(null);
  const close = () => setContent(null);

  return (
    <Ctx.Provider value={{ open: setContent, close }}>
      {children}
      <Modal visible={!!content} transparent animationType="slide" onRequestClose={close}>
        <KeyboardAvoidingView
          behavior={Platform.OS === 'ios' ? 'padding' : undefined}
          style={styles.fill}
        >
          <Pressable style={[styles.veil, { backgroundColor: colors.scrim }]} onPress={close} />
          <View
            style={[
              styles.sheet,
              { backgroundColor: colors.elevated, borderColor: colors.border, paddingBottom: insets.bottom + 8 },
            ]}
          >
            <Text numberOfLines={2} style={[styles.title, { color: colors.textSecondary }]}>
              {content?.title}
            </Text>
            {content && 'actions' in content ? (
              <ScrollView keyboardShouldPersistTaps="handled">
                {content.actions.map((action, i) => (
                  <Pressable
                    key={i + action.label}
                    accessibilityRole="button"
                    accessibilityState={action.selected === undefined ? undefined : { selected: action.selected }}
                    disabled={action.tone === 'off' && !action.onPress}
                    onPress={() => {
                      close();
                      action.onPress?.();
                    }}
                    style={({ pressed }) => [
                      styles.action,
                      { backgroundColor: pressed ? colors.hover : 'transparent' },
                    ]}
                  >
                    {action.icon ? (
                      <Icon
                        name={action.icon}
                        size={19}
                        color={action.tone === 'danger' ? colors.danger : colors.textSecondary}
                      />
                    ) : null}
                    <View style={styles.actionWords}>
                    <Text
                      style={[
                        styles.actionText,
                        {
                          color:
                            action.tone === 'danger'
                              ? colors.danger
                              : action.tone === 'off'
                                ? colors.textSecondary
                                : colors.text,
                        },
                      ]}
                    >
                      {action.label}
                    </Text>
                    {action.detail ? (
                      <Text style={[styles.detail, { color: colors.textSecondary }]}>{action.detail}</Text>
                    ) : null}
                    </View>
                  </Pressable>
                ))}
              </ScrollView>
            ) : content ? (
              content.render(close)
            ) : null}
          </View>
        </KeyboardAvoidingView>
      </Modal>
    </Ctx.Provider>
  );
}

export function useSheet(): Sheet {
  const found = useContext(Ctx);
  if (!found) throw new Error('useSheet outside SheetProvider');
  return found;
}

const styles = StyleSheet.create({
  fill: { flex: 1, justifyContent: 'flex-end' },
  veil: StyleSheet.absoluteFill,
  sheet: {
    maxHeight: '80%',
    borderTopLeftRadius: 22,
    borderTopRightRadius: 22,
    borderWidth: 1,
    paddingTop: 12,
    width: '100%',
    maxWidth: 640,
    alignSelf: 'center',
  },
  title: { fontSize: 13, fontWeight: '600', paddingHorizontal: 16, paddingBottom: 8 },
  action: { minHeight: 52, flexDirection: 'row', alignItems: 'center', gap: 14, paddingHorizontal: 18, paddingVertical: 8 },
  actionWords: { flex: 1 },
  actionText: { fontSize: 16 },
  detail: { fontSize: 12, marginTop: 2 },
});
