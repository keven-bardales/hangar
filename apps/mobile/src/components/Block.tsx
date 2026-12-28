import { useState } from 'react';
import { Image, Linking, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import { ON_SCREEN, sized } from '../lib/api';
import { axis, short, type BlockBody, type DiffRow, type HangarBlock, type StepStatus, type Tone } from '../lib/blocks';
import { MONO, type Colors } from '../lib/theme';
import { useApp } from '../state/app';
import { Icon, type IconName } from './Icon';

/** Colours told apart by everyone, in a fixed order, for the light and the dark background. */
const SERIES = {
  light: ['#257de0', '#f47230', '#00b894', '#f2a600', '#ee7fac', '#008a17', '#6a4ce2', '#ec4647'],
  dark: ['#338ced', '#e76624', '#00a888', '#d28e05', '#e24d8b', '#0aac23', '#9887ef', '#eb6263'],
};

function toneColor(colors: Colors, tone: Tone): string {
  switch (tone) {
    case 'info':
      return colors.accent;
    case 'ok':
      return colors.working;
    case 'warn':
      return colors.needs;
    case 'danger':
      return colors.danger;
    default:
      return colors.textSecondary;
  }
}

const TONE_ICON: Record<Tone, IconName> = { neutral: 'info', info: 'info', ok: 'check', warn: 'alert', danger: 'alert' };
const STEP: Record<StepStatus, { icon: IconName | null; tone: Tone }> = {
  done: { icon: 'check', tone: 'ok' },
  doing: { icon: 'clock', tone: 'info' },
  failed: { icon: 'close', tone: 'danger' },
  todo: { icon: null, tone: 'neutral' },
};

type Of<T extends BlockBody['type']> = Extract<BlockBody, { type: T }>;

function Options({ body, colors }: { body: Of<'options'>; colors: Colors }) {
  const { t } = useApp();
  return (
    <View style={styles.stack}>
      {body.options.map((option, i) => (
        <View
          key={i}
          style={[
            styles.option,
            { backgroundColor: colors.elevated, borderColor: option.recommended ? colors.accent : colors.border },
          ]}
        >
          <View style={styles.line}>
            <Text style={[styles.strong, styles.flex, { color: colors.text }]}>{option.name}</Text>
            {option.recommended ? (
              <Text style={[styles.badge, { color: colors.accent, backgroundColor: colors.accentSoft }]}>{t.recommended}</Text>
            ) : null}
          </View>
          {option.summary ? <Text style={[styles.body, { color: colors.textSecondary }]}>{option.summary}</Text> : null}
          {[
            ...option.pros.map((said) => ({ said, icon: 'plus' as const, color: colors.working })),
            ...option.cons.map((said) => ({ said, icon: 'close' as const, color: colors.danger })),
          ].map((point, j) => (
            <View key={j} style={styles.point}>
              <Icon name={point.icon} size={14} color={point.color} />
              <Text style={[styles.body, styles.flex, { color: colors.text }]}>{point.said}</Text>
            </View>
          ))}
          {option.cost ? <Text style={[styles.small, { color: colors.textTertiary }]}>{option.cost}</Text> : null}
        </View>
      ))}
    </View>
  );
}

function Stats({ body, colors }: { body: Of<'stats'>; colors: Colors }) {
  return (
    <View style={styles.tiles}>
      {body.items.map((item, i) => (
        <View key={i} style={[styles.tile, { backgroundColor: colors.elevated }]}>
          <Text style={[styles.small, { color: colors.textSecondary }]}>{item.label}</Text>
          <Text style={[styles.value, { color: colors.text }]}>{item.value}</Text>
          {item.delta ? <Text style={[styles.small, { color: toneColor(colors, item.tone) }]}>{item.delta}</Text> : null}
        </View>
      ))}
    </View>
  );
}

function Legend({ names, tints, colors }: { names: string[]; tints: string[]; colors: Colors }) {
  return (
    <View style={styles.legend}>
      {names.map((name, i) => (
        <View key={i} style={styles.legendOne}>
          <View style={[styles.swatch, { backgroundColor: tints[i % tints.length] }]} />
          <Text style={[styles.small, { color: colors.textSecondary }]}>{name}</Text>
        </View>
      ))}
    </View>
  );
}

const PLOT = 160;
const AXIS = 40;

/** Bars side by side, or points joined by lines. A tap on a place says its values. */
function Plot({ body, colors, tints }: { body: Of<'chart'>; colors: Colors; tints: string[] }) {
  const [width, setWidth] = useState(0);
  const [at, setAt] = useState<number | null>(null);
  const bars = body.kind === 'bar';
  const ticks = axis(body.series.flatMap((s) => s.values), body.kind !== 'line');
  const low = ticks[0];
  const span = ticks[ticks.length - 1] - low;
  const y = (value: number) => PLOT - ((value - low) / span) * PLOT;
  const count = body.labels.length;
  const room = Math.max(0, width - AXIS);
  const slot = room / count;
  const x = (i: number) => slot * (i + 0.5);
  const every = Math.ceil(count / Math.max(1, Math.floor(room / 56)));
  const bar = Math.min(28, Math.max(1, (slot * 0.7) / body.series.length - 2));
  const unit = body.unit ? ' ' + body.unit : '';
  return (
    <View onLayout={(event) => setWidth(event.nativeEvent.layout.width)} style={styles.plotBox}>
      {width ? (
        <View style={{ height: PLOT + 22 }}>
          {ticks.map((tick) => (
            <View key={tick} style={[styles.grid, { top: y(tick) }]}>
              <Text numberOfLines={1} style={[styles.tick, { color: colors.textTertiary }]}>
                {short(tick)}
              </Text>
              <View style={[styles.gridLine, { backgroundColor: colors.border }]} />
            </View>
          ))}
          <View style={[styles.plot, { left: AXIS }]}>
            {at === null ? null : (
              <View style={[styles.cursor, { left: x(at) - slot / 2, width: slot, backgroundColor: colors.hover }]} />
            )}
            {body.series.map((series, s) =>
              series.values.map((value, i) => {
                const tint = tints[s % tints.length];
                if (bars) {
                  const from = Math.min(y(value), y(0));
                  const left = x(i) + (s - body.series.length / 2) * (bar + 2) + 1;
                  return (
                    <View
                      key={s + ':' + i}
                      style={[styles.mark, { left, top: from, width: bar, height: Math.abs(y(value) - y(0)), backgroundColor: tint }]}
                    />
                  );
                }
                const next = series.values[i + 1];
                const dx = slot;
                const dy = next === undefined ? 0 : y(next) - y(value);
                const long = Math.hypot(dx, dy);
                return (
                  <View key={s + ':' + i}>
                    {next === undefined ? null : (
                      <View
                        style={[
                          styles.stroke,
                          {
                            left: (x(i) + x(i + 1)) / 2 - long / 2,
                            top: (y(value) + y(next)) / 2 - 1,
                            width: long,
                            backgroundColor: tint,
                            transform: [{ rotate: Math.atan2(dy, dx) + 'rad' }],
                          },
                        ]}
                      />
                    )}
                    {count <= 24 || at === i ? (
                      <View
                        style={[styles.dot, { left: x(i) - 5, top: y(value) - 5, backgroundColor: tint, borderColor: colors.panel }]}
                      />
                    ) : null}
                  </View>
                );
              }),
            )}
            {body.labels.map((label, i) => (
              <Pressable
                key={i}
                accessibilityRole="button"
                accessibilityLabel={label + ': ' + body.series.map((s) => s.name + ' ' + (s.values[i] ?? '') + unit).join(', ')}
                onPress={() => setAt(at === i ? null : i)}
                style={[styles.hit, { left: slot * i, width: slot }]}
              />
            ))}
            {body.labels.map((label, i) =>
              i % every ? null : (
                <Text
                  key={i}
                  numberOfLines={1}
                  style={[styles.label, { left: x(i) - (slot * every) / 2, width: slot * every, color: colors.textTertiary }]}
                >
                  {label}
                </Text>
              ),
            )}
          </View>
        </View>
      ) : null}
      {at === null ? null : (
        <Text style={[styles.small, { color: colors.text }]}>
          {body.labels[at] + ': '}
          {body.series.map((s) => (body.series.length > 1 ? s.name + ' ' : '') + (s.values[at] ?? '') + unit).join(' · ')}
        </Text>
      )}
    </View>
  );
}

/** Parts of a whole as bars with their share, which a narrow screen shows better than a pie. */
function Shares({ body, colors, tints }: { body: Of<'chart'>; colors: Colors; tints: string[] }) {
  const values = body.labels.map((_, i) => Math.max(0, body.series[0].values[i] ?? 0));
  const all = values.reduce((sum, value) => sum + value, 0) || 1;
  return (
    <View style={styles.stack}>
      {body.labels.map((label, i) => (
        <Bar
          key={i}
          label={label}
          said={short(values[i]) + (body.unit ? ' ' + body.unit : '') + ' (' + Math.round((values[i] / all) * 100) + ' %)'}
          part={values[i] / all}
          tint={tints[0]}
          colors={colors}
        />
      ))}
    </View>
  );
}

function Bar({ label, said, part, tint, colors }: { label: string; said: string; part: number; tint: string; colors: Colors }) {
  const width = (Math.max(0, Math.min(1, part)) * 100 + '%') as `${number}%`;
  return (
    <View style={styles.barRow}>
      <View style={styles.line}>
        <Text style={[styles.body, styles.flex, { color: colors.text }]}>{label}</Text>
        <Text style={[styles.small, { color: colors.textSecondary }]}>{said}</Text>
      </View>
      <View style={[styles.track, { backgroundColor: colors.selected }]}>
        <View style={[styles.fill, { width, backgroundColor: tint }]} />
      </View>
    </View>
  );
}

function Flow({ body, colors }: { body: Of<'flow'>; colors: Colors }) {
  return (
    <View style={styles.stack}>
      {body.nodes.map((node, i) => (
        <View key={i}>
          <View style={[styles.node, { backgroundColor: colors.elevated, borderLeftColor: toneColor(colors, node.tone) }]}>
            <Text style={[styles.body, { color: colors.text }]}>{node.label}</Text>
          </View>
          {node.to.map((to, j) => {
            // An arrow to the one right below needs no name.
            const below = body.nodes[i + 1]?.label === to.node;
            const said = [to.label, below && node.to.length === 1 ? '' : to.node].filter(Boolean).join(': ');
            return (
              <View key={j} style={styles.arrow}>
                <Icon name="arrow-down" size={14} color={colors.textTertiary} />
                <Text style={[styles.small, styles.flex, { color: colors.textSecondary }]}>{said}</Text>
              </View>
            );
          })}
        </View>
      ))}
    </View>
  );
}

function Rows({ rows, colors }: { rows: { icon: IconName | null; color: string; label: string; detail: string; at?: string }[]; colors: Colors }) {
  return (
    <View style={styles.stack}>
      {rows.map((one, i) => (
        <View key={i} style={styles.point}>
          <View style={styles.status}>
            {one.icon ? (
              <Icon name={one.icon} size={15} color={one.color} />
            ) : (
              <View style={[styles.ring, { borderColor: one.color }]} />
            )}
          </View>
          <View style={styles.flex}>
            {one.at ? <Text style={[styles.small, { color: colors.textTertiary }]}>{one.at}</Text> : null}
            <Text style={[styles.body, { color: colors.text }]}>{one.label}</Text>
            {one.detail ? <Text style={[styles.small, { color: colors.textSecondary }]}>{one.detail}</Text> : null}
          </View>
        </View>
      ))}
    </View>
  );
}

const SIGN: Record<DiffRow['mark'], string> = { add: '+', del: '-', same: ' ', hunk: ' ' };

function Diff({ body, colors }: { body: Of<'diff'>; colors: Colors }) {
  const paint = {
    add: { backgroundColor: colors.addedBg, color: colors.addedFg },
    del: { backgroundColor: colors.removedBg, color: colors.removedFg },
    hunk: { backgroundColor: colors.hunkBg, color: colors.textTertiary },
    same: { color: colors.textSecondary },
  };
  return (
    <View>
      {body.path ? <Text style={[styles.mono, { color: colors.textTertiary }]}>{body.path}</Text> : null}
      <ScrollView horizontal>
        <View style={styles.wide}>
          {body.rows.map((row, i) => (
            <Text key={i} style={[styles.mono, paint[row.mark]]}>
              {SIGN[row.mark] + ' ' + row.text}
            </Text>
          ))}
        </View>
      </ScrollView>
    </View>
  );
}

function Picture({ body, colors, pictureUrl }: { body: Of<'image'>; colors: Colors; pictureUrl?: (path: string) => string }) {
  const uri = body.path ? pictureUrl?.(body.path) : body.url;
  if (!uri) return null;
  return (
    <Pressable accessibilityRole="imagebutton" accessibilityLabel={body.caption} onPress={() => void Linking.openURL(uri)}>
      {/* The page may only load pictures from Hangar; one from the web opens in its own tab. */}
      {body.path ? (
        <Image source={{ uri: sized(uri, ON_SCREEN) }} resizeMode="contain" style={[styles.picture, { backgroundColor: colors.elevated }]} />
      ) : (
        <Text style={[styles.body, { color: colors.accent }]}>{body.url}</Text>
      )}
      {body.caption ? <Text style={[styles.small, { color: colors.textSecondary }]}>{body.caption}</Text> : null}
    </Pressable>
  );
}

function Body({ body, colors, tints, pictureUrl }: { body: BlockBody; colors: Colors; tints: string[]; pictureUrl?: (path: string) => string }) {
  switch (body.type) {
    case 'options':
      return <Options body={body} colors={colors} />;
    case 'stats':
      return <Stats body={body} colors={colors} />;
    case 'chart':
      if (body.kind === 'pie' || body.kind === 'donut') return <Shares body={body} colors={colors} tints={tints} />;
      return (
        <>
          <Plot body={body} colors={colors} tints={tints} />
          {body.series.length > 1 ? <Legend names={body.series.map((s) => s.name)} tints={tints} colors={colors} /> : null}
        </>
      );
    case 'flow':
      return <Flow body={body} colors={colors} />;
    case 'steps':
      return (
        <Rows
          colors={colors}
          rows={body.steps.map((s) => ({ ...s, icon: STEP[s.status].icon, color: toneColor(colors, STEP[s.status].tone) }))}
        />
      );
    case 'timeline':
      return <Rows colors={colors} rows={body.events.map((e) => ({ ...e, icon: null, color: toneColor(colors, e.tone) }))} />;
    case 'callout':
      return <Rows colors={colors} rows={[{ icon: TONE_ICON[body.tone], color: toneColor(colors, body.tone), label: body.text, detail: '' }]} />;
    case 'kv':
      return (
        <View style={styles.stack}>
          {body.rows.map(([key, value], i) => (
            <View key={i} style={styles.kv}>
              <Text style={[styles.small, styles.key, { color: colors.textTertiary }]}>{key}</Text>
              <Text selectable style={[styles.body, styles.flex, { color: colors.text }]}>
                {value}
              </Text>
            </View>
          ))}
        </View>
      );
    case 'json':
      return (
        <ScrollView horizontal>
          <Text selectable style={[styles.mono, { color: colors.text }]}>
            {body.text}
          </Text>
        </ScrollView>
      );
    case 'diff':
      return <Diff body={body} colors={colors} />;
    case 'image':
      return <Picture body={body} colors={colors} pictureUrl={pictureUrl} />;
    case 'tree':
      return (
        <View>
          {body.rows.map((row, i) => (
            <View key={i} style={[styles.point, { paddingLeft: row.depth * 14 }]}>
              <Icon name={row.dir ? 'folder' : 'file'} size={13} color={row.highlight ? colors.accent : colors.textTertiary} />
              <Text style={[styles.mono, { color: row.highlight ? colors.accent : colors.text }]}>{row.name}</Text>
            </View>
          ))}
        </View>
      );
    case 'progress':
      return (
        <View style={styles.stack}>
          {body.items.map((item, i) => (
            <Bar
              key={i}
              label={item.label}
              said={short(item.value) + ' / ' + short(item.max)}
              part={item.max > 0 ? item.value / item.max : 0}
              tint={tints[0]}
              colors={colors}
            />
          ))}
        </View>
      );
  }
}

/** A `hangar` block, drawn. */
export function Block({ block, pictureUrl }: { block: HangarBlock; pictureUrl?: (path: string) => string }) {
  const { colors, isDark } = useApp();
  return (
    <View style={[styles.box, { backgroundColor: colors.panel }]}>
      {block.title ? <Text style={[styles.strong, { color: colors.text }]}>{block.title}</Text> : null}
      <Body body={block.body} colors={colors} tints={SERIES[isDark ? 'dark' : 'light']} pictureUrl={pictureUrl} />
    </View>
  );
}

const styles = StyleSheet.create({
  box: { borderRadius: 14, padding: 12, gap: 10 },
  flex: { flex: 1, minWidth: 0 },
  stack: { gap: 8 },
  line: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  strong: { fontSize: 15, lineHeight: 20, fontWeight: '600' },
  body: { fontSize: 14, lineHeight: 20 },
  small: { fontSize: 12.5, lineHeight: 17 },
  badge: { fontSize: 11.5, fontWeight: '600', paddingHorizontal: 8, paddingVertical: 3, borderRadius: 8, overflow: 'hidden' },
  option: { borderWidth: 1, borderRadius: 12, padding: 12, gap: 6 },
  point: { flexDirection: 'row', alignItems: 'flex-start', gap: 8 },
  tiles: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
  tile: { flexGrow: 1, flexBasis: 130, borderRadius: 12, padding: 12, gap: 2 },
  value: { fontSize: 22, lineHeight: 28, fontWeight: '700' },
  legend: { flexDirection: 'row', flexWrap: 'wrap', gap: 12 },
  legendOne: { flexDirection: 'row', alignItems: 'center', gap: 6 },
  swatch: { width: 10, height: 10, borderRadius: 3 },
  plotBox: { gap: 6, paddingTop: 8 },
  grid: { position: 'absolute', left: 0, right: 0, height: 1, flexDirection: 'row', alignItems: 'center' },
  gridLine: { flex: 1, height: StyleSheet.hairlineWidth },
  tick: { width: AXIS, paddingRight: 6, textAlign: 'right', fontSize: 11, lineHeight: 14 },
  plot: { position: 'absolute', top: 0, right: 0, height: PLOT + 22 },
  cursor: { position: 'absolute', top: 0, height: PLOT, borderRadius: 4 },
  mark: { position: 'absolute', borderTopLeftRadius: 4, borderTopRightRadius: 4 },
  stroke: { position: 'absolute', height: 2, borderRadius: 1 },
  dot: { position: 'absolute', width: 10, height: 10, borderRadius: 5, borderWidth: 1.5 },
  hit: { position: 'absolute', top: 0, height: PLOT + 22 },
  label: { position: 'absolute', top: PLOT + 5, textAlign: 'center', fontSize: 11, lineHeight: 14 },
  barRow: { gap: 4 },
  track: { height: 8, borderRadius: 4, overflow: 'hidden' },
  fill: { height: 8, borderRadius: 4 },
  node: { borderLeftWidth: 3, borderRadius: 10, paddingHorizontal: 12, paddingVertical: 9 },
  arrow: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingLeft: 12, paddingTop: 6 },
  status: { width: 18, height: 20, alignItems: 'center', justifyContent: 'center' },
  ring: { width: 10, height: 10, borderRadius: 5, borderWidth: 2 },
  kv: { flexDirection: 'row', gap: 10, alignItems: 'baseline' },
  key: { width: 110 },
  mono: { fontFamily: MONO, fontSize: 12, lineHeight: 18 },
  wide: { minWidth: '100%' },
  picture: { width: '100%', height: 220, borderRadius: 10 },
});
