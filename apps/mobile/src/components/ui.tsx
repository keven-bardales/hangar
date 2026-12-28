import { router } from 'expo-router';
import type { ReactNode } from 'react';
import {
  ActivityIndicator,
  Pressable,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  View,
  type StyleProp,
  type TextInputProps,
  type TextStyle,
  type ViewStyle,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import type { KeyName } from '../lib/types';
import { useApp } from '../state/app';
import { Icon, type IconName } from './Icon';

/** The smallest a thumb target gets. */
export const TOUCH = 44;

/** Back to the previous screen, or to the list when the app was opened straight here. */
export function goBack() {
  if (router.canGoBack()) router.back();
  else router.replace('/');
}

export function Header({
  title,
  sub,
  back = true,
  right,
  onBack,
}: {
  title: string;
  sub?: ReactNode;
  back?: boolean;
  right?: ReactNode;
  onBack?: () => void;
}) {
  const { colors, t } = useApp();
  const insets = useSafeAreaInsets();
  return (
    <View
      style={[
        styles.header,
        { paddingTop: insets.top + 6, backgroundColor: colors.base, borderBottomColor: colors.border },
      ]}
    >
      {back ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t.back}
          onPress={onBack ?? goBack}
          style={styles.headerBack}
          hitSlop={8}
        >
          <Icon name="arrow-left" size={22} color={colors.text} />
        </Pressable>
      ) : null}
      <View style={styles.headerText}>
        <Text numberOfLines={1} style={[styles.title, { color: colors.text }]}>
          {title}
        </Text>
        {sub ? (
          typeof sub === 'string' ? (
            <Text numberOfLines={1} style={[styles.sub, { color: colors.textSecondary }]}>
              {sub}
            </Text>
          ) : (
            sub
          )
        ) : null}
      </View>
      {right ? <View style={styles.headerRight}>{right}</View> : null}
    </View>
  );
}

export function Btn({
  label,
  onPress,
  tone = 'plain',
  disabled,
  small,
  style,
  accessibilityLabel,
  icon,
}: {
  label: string;
  onPress: () => void;
  tone?: 'plain' | 'primary' | 'danger' | 'quiet';
  disabled?: boolean;
  small?: boolean;
  style?: StyleProp<ViewStyle>;
  accessibilityLabel?: string;
  /** Drawn before the label, or alone when the label is empty. */
  icon?: IconName;
}) {
  const { colors } = useApp();
  const background =
    tone === 'primary' ? colors.accent : tone === 'quiet' ? 'transparent' : colors.elevated;
  const color =
    tone === 'primary' ? colors.onAccent : tone === 'danger' ? colors.danger : colors.text;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={accessibilityLabel ?? label}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        styles.btn,
        small && styles.btnSmall,
        {
          backgroundColor: pressed ? colors.hover : background,
          borderColor: tone === 'quiet' ? 'transparent' : colors.border,
          opacity: disabled ? 0.5 : 1,
        },
        style,
      ]}
    >
      {icon ? <Icon name={icon} size={16} color={color} /> : null}
      {label ? (
        <Text style={[styles.btnText, small && styles.btnTextSmall, { color }]} numberOfLines={1}>
          {label}
        </Text>
      ) : null}
    </Pressable>
  );
}

/** Lines added and removed, as git counts them. */
export function Counts({ added, removed }: { added?: number; removed?: number }) {
  const { colors } = useApp();
  if (!added && !removed) return null;
  return (
    <Text style={styles.counts}>
      <Text style={{ color: colors.addedFg }}>+{added ?? 0}</Text>
      <Text style={{ color: colors.removedFg }}> -{removed ?? 0}</Text>
    </Text>
  );
}

/** One line that opens something, for the end of a conversation. */
export function Strip({
  icon,
  label,
  onPress,
  children,
}: {
  icon: IconName;
  label: string;
  onPress: () => void;
  children?: ReactNode;
}) {
  const { colors } = useApp();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      style={({ pressed }) => [styles.strip, { backgroundColor: pressed ? colors.hover : colors.panel }]}
    >
      <Icon name={icon} size={17} color={colors.textSecondary} />
      <Text numberOfLines={1} style={[styles.stripText, { color: colors.text }]}>
        {label}
      </Text>
      {children}
      <Icon name="chevron-right" size={16} color={colors.textTertiary} />
    </Pressable>
  );
}

/** A round target with only an icon; `label` is what a screen reader says. */
export function IconBtn({
  icon,
  label,
  onPress,
  color,
  on,
  badge,
}: {
  icon: IconName;
  label: string;
  onPress: () => void;
  color?: string;
  /** Marks the one that is showing, among several. */
  on?: boolean;
  badge?: number;
}) {
  const { colors } = useApp();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      accessibilityState={on === undefined ? undefined : { selected: on }}
      style={({ pressed }) => [styles.iconBtn, (pressed || on) && { backgroundColor: colors.selected }]}
    >
      <Icon name={icon} size={21} color={color ?? (on ? colors.text : colors.textSecondary)} />
      {badge ? (
        <Text style={[styles.badge, { backgroundColor: colors.needs, color: colors.onNeeds }]}>{badge}</Text>
      ) : null}
    </Pressable>
  );
}

export function Chip({
  label,
  count,
  on,
  onPress,
}: {
  label: string;
  count?: number;
  on?: boolean;
  onPress: () => void;
}) {
  const { colors } = useApp();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityState={{ selected: !!on }}
      onPress={onPress}
      style={[
        styles.chip,
        {
          backgroundColor: on ? colors.selected : 'transparent',
          borderColor: on ? colors.selected : colors.border,
        },
      ]}
    >
      <Text style={[styles.chipText, { color: on ? colors.text : colors.textSecondary }]}>{label}</Text>
      {count !== undefined ? (
        <Text style={[styles.chipCount, { color: colors.textSecondary }]}>{count}</Text>
      ) : null}
    </Pressable>
  );
}

export function Segmented<T extends string>({
  items,
  value,
  onChange,
}: {
  items: { id: T; label: string }[];
  value: T;
  onChange: (id: T) => void;
}) {
  const { colors } = useApp();
  return (
    <View style={[styles.segmented, { backgroundColor: colors.elevated, borderColor: colors.border }]}>
      {items.map((item) => (
        <Pressable
          key={item.id}
          accessibilityRole="tab"
          accessibilityState={{ selected: item.id === value }}
          onPress={() => onChange(item.id)}
          style={[styles.segment, item.id === value && { backgroundColor: colors.selected }]}
        >
          <Text
            style={[
              styles.segmentText,
              { color: item.id === value ? colors.text : colors.textSecondary },
            ]}
          >
            {item.label}
          </Text>
        </Pressable>
      ))}
    </View>
  );
}

export function Empty({ text, busy }: { text: string; busy?: boolean }) {
  const { colors } = useApp();
  return (
    <View style={styles.empty}>
      {busy ? <ActivityIndicator color={colors.textSecondary} /> : null}
      <Text style={[styles.emptyText, { color: colors.textSecondary }]}>{text}</Text>
    </View>
  );
}

export function Field(props: TextInputProps & { style?: StyleProp<TextStyle> }) {
  const { colors } = useApp();
  return (
    <TextInput
      placeholderTextColor={colors.textTertiary}
      autoCapitalize="none"
      autoCorrect={false}
      {...props}
      style={[
        styles.field,
        { color: colors.text, backgroundColor: colors.elevated, borderColor: colors.border },
        props.style,
      ]}
    />
  );
}

/** A tappable row of a list: an icon or mark, a name, and marks on the right. */
export function Row({
  icon,
  status,
  title,
  detail,
  marks,
  onPress,
  dim,
  iconColor,
}: {
  icon?: IconName;
  /** What happened to a file (`M`, `A`, `D`, `?`), in the icon's place. */
  status?: string;
  title: string;
  detail?: string;
  marks?: string[];
  onPress?: () => void;
  dim?: boolean;
  iconColor?: string;
}) {
  const { colors } = useApp();
  return (
    <Pressable
      accessibilityRole={onPress ? 'button' : undefined}
      onPress={onPress}
      disabled={!onPress}
      style={({ pressed }) => [
        styles.row,
        { borderBottomColor: colors.border, backgroundColor: pressed ? colors.hover : 'transparent' },
      ]}
    >
      {icon !== undefined ? (
        <Icon name={icon} size={18} color={iconColor ?? colors.textSecondary} />
      ) : null}
      {status ? <Text style={[styles.rowStatus, { color: colors.textSecondary }]}>{status}</Text> : null}
      <View style={styles.rowText}>
        <Text
          numberOfLines={2}
          style={[styles.rowTitle, { color: dim ? colors.textTertiary : colors.text }]}
        >
          {title}
        </Text>
        {detail ? (
          <Text numberOfLines={2} style={[styles.rowDetail, { color: colors.textSecondary }]}>
            {detail}
          </Text>
        ) : null}
      </View>
      {(marks || []).map((mark) => (
        <Text key={mark} style={[styles.mark, { color: colors.textSecondary, borderColor: colors.border }]}>
          {mark}
        </Text>
      ))}
    </Pressable>
  );
}

/** A setting that is on or off, with what it does. */
export function SwitchRow({
  label,
  value,
  onChange,
}: {
  label: string;
  value: boolean;
  onChange: (on: boolean) => void;
}) {
  const { colors } = useApp();
  return (
    <View style={[styles.switchRow, { borderBottomColor: colors.border }]}>
      <Text style={[styles.switchText, { color: colors.text }]}>{label}</Text>
      <Switch value={value} onValueChange={onChange} accessibilityLabel={label} />
    </View>
  );
}

export function SectionTitle({ text }: { text: string }) {
  const { colors } = useApp();
  return <Text style={[styles.section, { color: colors.textSecondary }]}>{text}</Text>;
}

export function Note({ text, tone = 'info' }: { text: string; tone?: 'info' | 'danger' }) {
  const { colors } = useApp();
  if (!text) return null;
  return (
    <View
      style={[
        styles.note,
        {
          backgroundColor: tone === 'danger' ? colors.removedBg : colors.attention,
          borderColor: colors.border,
        },
      ]}
    >
      <Text style={{ color: tone === 'danger' ? colors.danger : colors.text }}>{text}</Text>
    </View>
  );
}

const KEYS: { key: KeyName; label: string }[] = [
  { key: 'enter', label: 'Enter' },
  { key: 'esc', label: 'Esc' },
  { key: 'up', label: '↑' },
  { key: 'down', label: '↓' },
  { key: 'left', label: '←' },
  { key: 'right', label: '→' },
  { key: 'tab', label: 'Tab' },
  { key: 'shift-tab', label: '⇧Tab' },
  { key: 'ctrl-c', label: 'Ctrl+C' },
  { key: 'space', label: '␣' },
];

/** The ten keys the server accepts, for prompts text cannot answer. */
export function KeysRow({ onKey, more }: { onKey: (key: KeyName) => void; more?: ReactNode }) {
  const { colors } = useApp();
  return (
    <ScrollView
      horizontal
      showsHorizontalScrollIndicator={false}
      keyboardShouldPersistTaps="handled"
      contentContainerStyle={styles.keys}
      style={{ backgroundColor: colors.panel, borderTopColor: colors.border, borderTopWidth: 1, flexGrow: 0 }}
    >
      {KEYS.map((k) => (
        <Btn key={k.key} small label={k.label} accessibilityLabel={k.key} onPress={() => onKey(k.key)} />
      ))}
      {more}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  header: {
    flexDirection: 'row',
    alignItems: 'center',
    paddingHorizontal: 8,
    paddingBottom: 8,
    borderBottomWidth: 1,
    gap: 4,
  },
  headerBack: { width: TOUCH, height: TOUCH, alignItems: 'center', justifyContent: 'center' },
  headerText: { flex: 1, minWidth: 0, paddingHorizontal: 4 },
  headerRight: { flexDirection: 'row', alignItems: 'center', gap: 4 },
  title: { fontSize: 17, fontWeight: '600' },
  sub: { fontSize: 12, marginTop: 1 },
  iconBtn: { width: TOUCH, height: TOUCH, borderRadius: TOUCH / 2, alignItems: 'center', justifyContent: 'center' },
  btn: {
    minHeight: TOUCH,
    paddingHorizontal: 14,
    borderRadius: 8,
    borderWidth: 1,
    flexDirection: 'row',
    gap: 6,
    alignItems: 'center',
    justifyContent: 'center',
  },
  btnSmall: { minHeight: 36, minWidth: 40, paddingHorizontal: 10 },
  btnText: { fontSize: 15, fontWeight: '600' },
  btnTextSmall: { fontSize: 13 },
  chip: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    minHeight: 36,
    paddingHorizontal: 12,
    borderRadius: 18,
    borderWidth: 1,
  },
  chipText: { fontSize: 14, fontWeight: '500' },
  chipCount: { fontSize: 12 },
  segmented: { flexDirection: 'row', borderRadius: 8, borderWidth: 1, padding: 2, margin: 8 },
  segment: { flex: 1, minHeight: 38, alignItems: 'center', justifyContent: 'center', borderRadius: 6 },
  segmentText: { fontSize: 14, fontWeight: '600' },
  empty: { padding: 32, alignItems: 'center', gap: 12 },
  emptyText: { fontSize: 15, textAlign: 'center' },
  field: {
    minHeight: TOUCH,
    borderWidth: 1,
    borderRadius: 8,
    paddingHorizontal: 12,
    fontSize: 16,
  },
  rowStatus: { width: 18, textAlign: 'center', fontSize: 14, fontWeight: '700' },
  row: {
    flexDirection: 'row',
    alignItems: 'center',
    minHeight: 52,
    paddingHorizontal: 14,
    paddingVertical: 8,
    borderBottomWidth: StyleSheet.hairlineWidth,
    gap: 10,
  },
  rowText: { flex: 1, minWidth: 0 },
  rowTitle: { fontSize: 15 },
  rowDetail: { fontSize: 12, marginTop: 2 },
  mark: {
    fontSize: 11,
    borderWidth: 1,
    borderRadius: 4,
    paddingHorizontal: 5,
    paddingVertical: 1,
    overflow: 'hidden',
  },
  counts: { fontSize: 13, fontWeight: '500' },
  strip: {
    minHeight: TOUCH,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 10,
    marginHorizontal: 12,
    marginVertical: 3,
    paddingHorizontal: 14,
    borderRadius: 14,
  },
  stripText: { flex: 1, fontSize: 14, fontWeight: '500' },
  badge: {
    position: 'absolute',
    top: 3,
    right: 2,
    minWidth: 17,
    paddingHorizontal: 4,
    borderRadius: 9,
    overflow: 'hidden',
    textAlign: 'center',
    fontSize: 11,
    lineHeight: 17,
    fontWeight: '700',
  },
  section: {
    fontSize: 13,
    fontWeight: '600',
    paddingHorizontal: 14,
    paddingTop: 16,
    paddingBottom: 6,
  },
  note: { margin: 8, padding: 10, borderRadius: 8, borderWidth: 1 },
  keys: { gap: 6, padding: 6 },
  switchRow: {
    flexDirection: 'row',
    alignItems: 'center',
    minHeight: 52,
    paddingRight: 14,
    borderBottomWidth: StyleSheet.hairlineWidth,
  },
  switchText: { flex: 1, fontSize: 14, paddingHorizontal: 14, paddingVertical: 6, lineHeight: 20 },
});
