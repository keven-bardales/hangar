import * as Clipboard from 'expo-clipboard';
import { memo, useMemo, useState } from 'react';
import { Linking, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import { parseBlock } from '../lib/blocks';
import { namedFile } from '../lib/chat';
import { parseMarkdown, safeUrl, type Inline } from '../lib/markdown';
import { MONO, type Colors } from '../lib/theme';
import { useApp } from '../state/app';
import { Block } from './Block';

type OnFile = (path: string, line?: number) => void;

function Inlines({ parts, colors, onFile }: { parts: Inline[]; colors: Colors; onFile?: OnFile }) {
  return (
    <>
      {parts.map((part, i) => {
        switch (part.kind) {
          case 'strong':
            return (
              <Text key={i} style={styles.strong}>
                {part.text}
              </Text>
            );
          case 'em':
            return (
              <Text key={i} style={styles.em}>
                {part.text}
              </Text>
            );
          case 'strike':
            return (
              <Text key={i} style={styles.strike}>
                {part.text}
              </Text>
            );
          case 'code': {
            const file = onFile ? namedFile(part.text) : null;
            return (
              <Text
                key={i}
                onPress={file ? () => onFile?.(file.path, file.line) : undefined}
                style={[
                  styles.inlineCode,
                  { backgroundColor: colors.panel, color: file ? colors.accent : colors.text },
                  file && styles.underline,
                ]}
              >
                {part.text}
              </Text>
            );
          }
          case 'link': {
            const url = safeUrl(part.url);
            return (
              <Text
                key={i}
                onPress={url ? () => void Linking.openURL(url) : undefined}
                style={[{ color: colors.accent }, styles.underline]}
              >
                {part.text}
              </Text>
            );
          }
          default:
            return <Text key={i}>{part.text}</Text>;
        }
      })}
    </>
  );
}

function Lines({ lines, colors, onFile }: { lines: Inline[][]; colors: Colors; onFile?: OnFile }) {
  return (
    <>
      {lines.map((line, i) => (
        <Text key={i}>
          {i > 0 ? '\n' : ''}
          <Inlines parts={line} colors={colors} onFile={onFile} />
        </Text>
      ))}
    </>
  );
}

export function CodeBlock({ text, language }: { text: string; language?: string }) {
  const { colors, t } = useApp();
  const [wrap, setWrap] = useState(false);
  const [copied, setCopied] = useState(false);
  const body = (
    <Text selectable style={[styles.code, { color: colors.text }]}>
      {text}
    </Text>
  );
  return (
    <View style={[styles.codeBox, { backgroundColor: colors.panel, borderColor: colors.border }]}>
      <View style={styles.codeBar}>
        <Text style={[styles.codeLang, { color: colors.textTertiary }]}>{language || t.code}</Text>
        <Pressable accessibilityRole="button" onPress={() => setWrap(!wrap)} hitSlop={8} style={styles.codeBtn}>
          <Text style={{ color: colors.textSecondary, fontSize: 12 }}>{wrap ? t.noWrap : t.wrap}</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          hitSlop={8}
          style={styles.codeBtn}
          onPress={async () => {
            await Clipboard.setStringAsync(text);
            setCopied(true);
            setTimeout(() => setCopied(false), 1200);
          }}
        >
          <Text style={{ color: colors.accent, fontSize: 12 }}>{copied ? t.copied : t.copy}</Text>
        </Pressable>
      </View>
      {wrap ? (
        <View style={styles.codePad}>{body}</View>
      ) : (
        <ScrollView horizontal contentContainerStyle={styles.codePad}>
          {body}
        </ScrollView>
      )}
    </View>
  );
}

/** A message from the agent or from him, drawn from its markdown. */
export const Markdown = memo(function Markdown({
  text,
  onFile,
  pictureUrl,
}: {
  text: string;
  onFile?: OnFile;
  pictureUrl?: (path: string) => string;
}) {
  const { colors } = useApp();
  const blocks = useMemo(
    () =>
      parseMarkdown(text).map((block) => ({
        ...block,
        drawn: block.kind === 'code' ? parseBlock(block.language, block.text) : null,
      })),
    [text],
  );
  const base = [styles.text, { color: colors.text }];
  return (
    <View style={styles.gap}>
      {blocks.map((block, i) => {
        switch (block.kind) {
          case 'heading':
            return (
              <Text key={i} style={[base, styles.heading, block.level > 2 && styles.headingSmall]}>
                <Inlines parts={block.inline} colors={colors} onFile={onFile} />
              </Text>
            );
          case 'paragraph':
            return (
              <Text key={i} selectable style={base}>
                <Lines lines={block.lines} colors={colors} onFile={onFile} />
              </Text>
            );
          case 'quote':
            return (
              <View key={i} style={[styles.quote, { borderLeftColor: colors.borderStrong }]}>
                <Text style={[base, { color: colors.textSecondary }]}>
                  <Lines lines={block.lines} colors={colors} onFile={onFile} />
                </Text>
              </View>
            );
          case 'footer':
            return (
              <View key={i} style={[styles.footer, { backgroundColor: colors.panel, borderColor: colors.border }]}>
                <Text style={base}>
                  <Lines lines={block.lines} colors={colors} onFile={onFile} />
                </Text>
              </View>
            );
          case 'list':
            return (
              <View key={i} style={styles.list}>
                {block.items.map((item, j) => (
                  <View key={j} style={styles.item}>
                    <Text style={[base, styles.bullet, { color: colors.textSecondary }]}>
                      {block.ordered ? j + 1 + '.' : '•'}
                    </Text>
                    <Text selectable style={[base, styles.flex]}>
                      <Inlines parts={item} colors={colors} onFile={onFile} />
                    </Text>
                  </View>
                ))}
              </View>
            );
          case 'code':
            if (block.drawn) return <Block key={i} block={block.drawn} pictureUrl={pictureUrl} />;
            return <CodeBlock key={i} text={block.text} language={block.language} />;
          case 'table':
            return (
              <ScrollView key={i} horizontal>
                <View style={[styles.table, { borderColor: colors.border }]}>
                  {[block.head, ...block.rows].map((row, r) => (
                    <View
                      key={r}
                      style={[
                        styles.tr,
                        { borderColor: colors.border, backgroundColor: r === 0 ? colors.panel : 'transparent' },
                      ]}
                    >
                      {row.map((cell, c) => (
                        <Text key={c} style={[base, styles.td, r === 0 && styles.strong, { borderColor: colors.border }]}>
                          <Inlines parts={cell} colors={colors} onFile={onFile} />
                        </Text>
                      ))}
                    </View>
                  ))}
                </View>
              </ScrollView>
            );
          case 'rule':
            return <View key={i} style={[styles.rule, { backgroundColor: colors.border }]} />;
        }
        return null;
      })}
    </View>
  );
});

const styles = StyleSheet.create({
  gap: { gap: 8 },
  text: { fontSize: 15, lineHeight: 22 },
  heading: { fontSize: 18, fontWeight: '700' },
  headingSmall: { fontSize: 16 },
  strong: { fontWeight: '700' },
  em: { fontStyle: 'italic' },
  strike: { textDecorationLine: 'line-through' },
  underline: { textDecorationLine: 'underline' },
  inlineCode: { fontFamily: MONO, fontSize: 13 },
  quote: { borderLeftWidth: 3, paddingLeft: 10 },
  footer: { borderWidth: 1, borderRadius: 8, padding: 10 },
  list: { gap: 4 },
  item: { flexDirection: 'row', gap: 6 },
  bullet: { minWidth: 16 },
  flex: { flex: 1 },
  codeBox: { borderWidth: 1, borderRadius: 8, overflow: 'hidden' },
  codeBar: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: 10, paddingTop: 6, gap: 14 },
  codeLang: { flex: 1, fontSize: 11 },
  codeBtn: { paddingVertical: 4 },
  codePad: { padding: 10 },
  code: { fontFamily: MONO, fontSize: 12.5, lineHeight: 18 },
  table: { borderWidth: 1, borderRadius: 6 },
  tr: { flexDirection: 'row', borderBottomWidth: StyleSheet.hairlineWidth },
  td: { width: 150, padding: 6, fontSize: 13, lineHeight: 18 },
  rule: { height: 1, marginVertical: 4 },
});
