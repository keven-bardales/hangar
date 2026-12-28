import { Text, type ColorValue } from 'react-native';

/** The desktop's icon font (`crates/hangar-next/assets/fonts/Lucide.ttf`) and its code points. */
export const ICON_FONT = 'Lucide';

const GLYPHS = {
  alert: 0xe077,
  archive: 0xe041,
  'arrow-down': 0xe042,
  'arrow-left': 0xe048,
  'arrow-up': 0xe04a,
  bell: 0xe059,
  branch: 0xe0e2,
  check: 0xe06c,
  'chevron-down': 0xe06d,
  'chevron-right': 0xe06f,
  clock: 0xe087,
  close: 0xe1b2,
  code: 0xe206,
  diff: 0xe359,
  /** Hides the list beside a conversation. */
  expand: 0xe21c,
  external: 0xe0b9,
  file: 0xe0c0,
  folder: 0xe0d7,
  globe: 0xe0e8,
  image: 0xe0f6,
  info: 0xe0f9,
  menu: 0xe115,
  message: 0xe117,
  mic: 0xe118,
  more: 0xe0b6,
  paperclip: 0xe12d,
  play: 0xe13c,
  plus: 0xe13d,
  'pull-request': 0xe0e5,
  refresh: 0xe145,
  rename: 0xe0cc,
  search: 0xe151,
  sliders: 0xe29a,
  stop: 0xe167,
  terminal: 0xe20a,
} as const;

export type IconName = keyof typeof GLYPHS;

/** One icon in one colour. What it means is said by the control around it, not by the glyph. */
export function Icon({ name, size = 20, color }: { name: IconName; size?: number; color: ColorValue }) {
  return (
    <Text
      aria-hidden
      allowFontScaling={false}
      style={{ fontFamily: ICON_FONT, fontSize: size, lineHeight: size * 1.1, width: size, textAlign: 'center', color }}
    >
      {String.fromCharCode(GLYPHS[name])}
    </Text>
  );
}
