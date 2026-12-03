// Colours from `crates/hangar-next/brand/tokens.toml`, the desktop's design tokens, so the
// phone and the window read as one product. Keep in step when the tokens change.

export interface Colors {
  base: string;
  panel: string;
  elevated: string;
  hover: string;
  selected: string;
  attention: string;
  scrim: string;
  border: string;
  borderStrong: string;
  text: string;
  textSecondary: string;
  textTertiary: string;
  textDisabled: string;
  accent: string;
  accentSoft: string;
  onAccent: string;
  danger: string;
  working: string;
  needs: string;
  done: string;
  paused: string;
  onNeeds: string;
  prOpen: string;
  prDraft: string;
  prMerged: string;
  prClosed: string;
  addedBg: string;
  addedFg: string;
  removedBg: string;
  removedFg: string;
  hunkBg: string;
  code: { k: string; s: string; c: string; n: string; y: string; f: string };
}

export const dark: Colors = {
  base: '#121212',
  panel: '#171717',
  elevated: '#1E1E1E',
  hover: '#242424',
  selected: '#2B2B2B',
  attention: '#2B2517',
  scrim: '#00000080',
  border: '#2B2B2B',
  borderStrong: '#3D3D3D',
  text: '#EDEDED',
  textSecondary: '#A8A8A8',
  textTertiary: '#969696',
  textDisabled: '#5C5C5C',
  accent: '#3B82F6',
  accentSoft: '#3B82F624',
  onAccent: '#121212',
  danger: '#F87171',
  working: '#4FD18B',
  needs: '#F2B84B',
  done: '#A1A1AA',
  paused: '#A99BFF',
  onNeeds: '#1A1306',
  prOpen: '#4FD18B',
  prDraft: '#969696',
  prMerged: '#A99BFF',
  prClosed: '#F87171',
  addedBg: '#4FD18B1A',
  addedFg: '#84E6B4',
  removedBg: '#F871711A',
  removedFg: '#FF9A94',
  hunkBg: '#3B82F614',
  code: { k: '#A99BFF', s: '#84E6B4', c: '#969696', n: '#F2B84B', y: '#60A5FA', f: '#F2B84B' },
};

export const light: Colors = {
  base: '#FBFBFD',
  panel: '#F3F4F7',
  elevated: '#FFFFFF',
  hover: '#E9EBF0',
  selected: '#DFE4F0',
  attention: '#EAE6E3',
  scrim: '#1A1E2633',
  border: '#D3D8E0',
  borderStrong: '#B9C0CC',
  text: '#1A1E26',
  textSecondary: '#4A5263',
  textTertiary: '#586070',
  textDisabled: '#A0A7B4',
  accent: '#2563EB',
  accentSoft: '#2563EB1F',
  onAccent: '#FFFFFF',
  danger: '#BF3A3E',
  working: '#0F6B41',
  needs: '#7F4900',
  done: '#4C5668',
  paused: '#5A3DBF',
  onNeeds: '#FFFFFF',
  prOpen: '#0F6B41',
  prDraft: '#586070',
  prMerged: '#5A3DBF',
  prClosed: '#BF3A3E',
  addedBg: '#0F6B411A',
  addedFg: '#0F6B41',
  removedBg: '#BF3A3E1A',
  removedFg: '#BF3A3E',
  hunkBg: '#2563EB12',
  code: { k: '#5A3DBF', s: '#0F6B41', c: '#586070', n: '#7F4900', y: '#1D4ED8', f: '#7F4900' },
};

export function stateColor(colors: Colors, state: string): string {
  switch (state) {
    case 'working':
      return colors.working;
    case 'needs-you':
      return colors.needs;
    case 'paused':
      return colors.paused;
    default:
      return colors.done;
  }
}

export function prColor(colors: Colors, state: string): string {
  switch (state) {
    case 'pr-open':
      return colors.prOpen;
    case 'pr-merged':
      return colors.prMerged;
    case 'pr-closed':
      return colors.prClosed;
    default:
      return colors.prDraft;
  }
}

export const MONO = 'monospace';
