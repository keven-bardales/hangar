import { router } from 'expo-router';
import { useEffect, useMemo, useState } from 'react';
import { Linking, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';

import { diffLines, type DiffLine, type LineComment } from '../lib/diff';
import { MONO, prColor } from '../lib/theme';
import type { ChangesReply, FileChange, Pr } from '../lib/types';
import { prefs } from '../platform/storage';
import { useApp, useClient } from '../state/app';
import type { Read } from '../state/session';
import { useSheet } from '../state/sheet';
import { Icon, type IconName } from './Icon';
import { Btn, Counts, Empty, Field, TOUCH } from './ui';

/** Past this a file is read on its own screen, which draws only what is in sight. */
const MAX_INLINE = 300;

const seenKey = (id: string) => 'hangar.seen.' + id;
/** What he saw of a file: with more lines changed, it is unseen again. */
const mark = (file: FileChange) => file.path + ' ' + (file.added ?? '') + ' ' + (file.removed ?? '');

function readSeen(id: string): string[] {
  try {
    return JSON.parse(prefs.get(seenKey(id)) ?? '[]') as string[];
  } catch {
    return [];
  }
}

interface Props {
  id: string;
  pr: Pr | null | undefined;
  changes: Read<ChangesReply>;
  comments: LineComment[];
  setComments(next: LineComment[]): void;
  /** Sends the agent a message and goes to the conversation. */
  onAsk(words: string): void;
}

function Check({ icon, color, text }: { icon: IconName; color: string; text: string }) {
  const { colors } = useApp();
  return (
    <View style={styles.check}>
      <Icon name={icon} size={16} color={color} />
      <Text style={[styles.flex, { color: colors.text, fontSize: 14 }]}>{text}</Text>
    </View>
  );
}

function PullRequest({ pr, onAsk }: { pr: Pr; onAsk: (words: string) => void }) {
  const { t, colors } = useApp();
  const sheet = useSheet();
  const checks = pr.checks;
  const open = pr.state === 'pr-open' || pr.state === 'pr-draft';
  const merge = () =>
    sheet.open({
      title: t.mergeAsk(pr.number),
      actions: [
        { label: t.mergeYes, icon: 'pull-request', onPress: () => onAsk(t.mergeWords(pr.number)) },
        { label: t.cancel, tone: 'off', onPress: () => {} },
      ],
    });
  return (
    <View style={[styles.pr, { backgroundColor: colors.panel }]}>
      <Text style={[styles.prTitle, { color: colors.text }]}>{pr.title || t.pullRequest(pr.number)}</Text>
      <Text style={{ color: prColor(colors, pr.state), fontSize: 14, fontWeight: '500' }}>
        {'#' + pr.number + ' ' + pr.label}
      </Text>
      {checks?.failing ? (
        <Check icon="alert" color={colors.danger} text={t.checksFailing(checks.failing) + ': ' + checks.failed.join(', ')} />
      ) : null}
      {checks?.running ? <Check icon="clock" color={colors.needs} text={t.checksRunning(checks.running)} /> : null}
      {checks?.passing ? <Check icon="check" color={colors.working} text={t.checksPassing(checks.passing)} /> : null}
      {pr.review === 'changes-requested' ? <Check icon="alert" color={colors.danger} text={t.reviewChanges} /> : null}
      {pr.review === 'approved' ? <Check icon="check" color={colors.working} text={t.reviewApproved} /> : null}
      <View style={styles.two}>
        <Btn icon="external" label="GitHub" onPress={() => void Linking.openURL(pr.url)} style={styles.flex} />
        {open ? <Btn tone="primary" label={t.merge} onPress={merge} style={styles.flex} /> : null}
      </View>
    </View>
  );
}

function CommentForm({ line, close, onSave }: { line: DiffLine; close: () => void; onSave: (text: string) => void }) {
  const { t, colors } = useApp();
  const [text, setText] = useState('');
  return (
    <View style={styles.form}>
      <Text numberOfLines={2} style={[styles.code, { color: colors.textSecondary }]}>
        {line.text.trim()}
      </Text>
      <Field value={text} onChangeText={setText} autoFocus multiline placeholder={t.commentHint} style={styles.area} />
      <Btn
        tone="primary"
        label={t.commentAdd}
        disabled={!text.trim()}
        onPress={() => {
          close();
          onSave(text);
        }}
      />
    </View>
  );
}

function Diff({ id, file, comments, setComments }: Pick<Props, 'id' | 'comments' | 'setComments'> & { file: FileChange }) {
  const { t, colors } = useApp();
  const client = useClient();
  const sheet = useSheet();
  const [patch, setPatch] = useState<string | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    client.patch(id, file.path, undefined, file.untracked).then(
      (reply) => alive && setPatch(reply.patch),
      (e: unknown) => alive && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      alive = false;
    };
  }, [client, id, file.path, file.untracked, file.added, file.removed]);
  const lines = useMemo(() => diffLines(patch ?? ''), [patch]);
  if (patch === null || !lines.length) {
    return <Empty busy={patch === null && !error} text={error || (patch === null ? t.readingDiff : t.noDiff)} />;
  }
  const comment = (line: DiffLine) =>
    sheet.open({
      title: t.commentTitle,
      render: (close) => (
        <CommentForm
          line={line}
          close={close}
          onSave={(text) => setComments([...comments, { path: file.path, no: line.no, code: line.text, text }])}
        />
      ),
    });
  return (
    <View style={{ backgroundColor: colors.panel }}>
      {lines.slice(0, MAX_INLINE).map((line, i) => {
        if (line.kind === 'hunk') {
          return (
            <Text key={i} numberOfLines={1} style={[styles.hunk, { color: colors.textTertiary, borderColor: colors.border }]}>
              {line.text || ' '}
            </Text>
          );
        }
        const said = comments.filter((c) => c.path === file.path && c.no === line.no && c.code === line.text);
        const tint = line.kind === 'add' ? colors.addedBg : line.kind === 'del' ? colors.removedBg : 'transparent';
        return (
          <View key={i}>
            <Pressable
              accessibilityRole="button"
              accessibilityHint={t.commentTitle}
              onPress={() => comment(line)}
              style={({ pressed }) => [styles.line, { backgroundColor: pressed ? colors.hover : tint }]}
            >
              <Text style={[styles.code, styles.no, { color: colors.textTertiary }]}>{line.no}</Text>
              <Text style={[styles.code, styles.sign, { color: colors.textSecondary }]}>
                {line.kind === 'add' ? '+' : line.kind === 'del' ? '-' : ' '}
              </Text>
              <Text style={[styles.code, styles.flex, { color: colors.text }]}>{line.text || ' '}</Text>
            </Pressable>
            {said.map((c, n) => (
              <Pressable
                key={n}
                accessibilityRole="button"
                accessibilityHint={t.commentRemove}
                onPress={() => setComments(comments.filter((other) => other !== c))}
                style={[styles.comment, { backgroundColor: colors.accentSoft }]}
              >
                <Text style={[styles.flex, { color: colors.text, fontSize: 14 }]}>{c.text}</Text>
                <Icon name="close" size={15} color={colors.textSecondary} />
              </Pressable>
            ))}
          </View>
        );
      })}
      {lines.length > MAX_INLINE ? (
        <View style={styles.pad}>
          <Btn
            small
            label={t.wholeDiff}
            onPress={() =>
              router.push({
                pathname: '/patch/[id]',
                params: { id, path: file.path, ...(file.untracked ? { untracked: '1' } : {}) },
              })
            }
          />
        </View>
      ) : null}
    </View>
  );
}

/** What the session changed: its pull request, each file's lines, and his comments on them. */
export function Changes({ id, pr, changes, comments, setComments, onAsk }: Props) {
  const { t, colors } = useApp();
  const [open, setOpen] = useState<string | null>(null);
  const [seen, setSeenState] = useState(() => readSeen(id));
  const files = changes.found?.files ?? [];
  const left = files.filter((file) => !seen.includes(mark(file))).length;

  const toggleSeen = (file: FileChange) => {
    const has = seen.includes(mark(file));
    const next = has ? seen.filter((m) => m !== mark(file)) : [...seen, mark(file)];
    setSeenState(next);
    prefs.set(seenKey(id), JSON.stringify(next));
    // Seen means done with it: the next one opens.
    if (!has) setOpen(files.find((f) => !next.includes(mark(f)))?.path ?? null);
  };

  return (
    <View style={styles.flex}>
      <ScrollView style={styles.flex} contentContainerStyle={styles.body}>
        {pr ? <PullRequest pr={pr} onAsk={onAsk} /> : null}
        {files.length ? (
          <Text style={[styles.hint, { color: colors.textSecondary }]}>{t.changesHint(left, files.length)}</Text>
        ) : (
          <Empty
            busy={!changes.found && !changes.error}
            text={changes.error || (changes.found ? changes.found.note || t.noChanges : t.readingDiff)}
          />
        )}
        {files.map((file) => {
          const at = file.path.lastIndexOf('/');
          const done = seen.includes(mark(file));
          return (
            <View key={file.path} style={[styles.file, { borderColor: colors.border }]}>
              <View style={styles.fileHead}>
                <Pressable
                  accessibilityRole="button"
                  accessibilityState={{ expanded: open === file.path }}
                  onPress={() => setOpen(open === file.path ? null : file.path)}
                  style={styles.fileName}
                >
                  <View style={styles.flex}>
                    <Text numberOfLines={1} style={{ color: done ? colors.textTertiary : colors.text, fontSize: 15 }}>
                      {file.path.slice(at + 1)}
                    </Text>
                    {at > 0 ? (
                      <Text numberOfLines={1} style={{ color: colors.textTertiary, fontSize: 12 }}>
                        {file.path.slice(0, at)}
                      </Text>
                    ) : null}
                  </View>
                  {file.added === undefined && file.removed === undefined ? (
                    <Text style={{ color: colors.textTertiary, fontSize: 13 }}>{file.untracked ? '?' : file.status}</Text>
                  ) : (
                    <Counts added={file.added} removed={file.removed} />
                  )}
                </Pressable>
                <Pressable
                  accessibilityRole="checkbox"
                  accessibilityState={{ checked: done }}
                  accessibilityLabel={t.seen + ': ' + file.path}
                  onPress={() => toggleSeen(file)}
                  style={styles.seen}
                >
                  <View
                    style={[
                      styles.circle,
                      done ? { backgroundColor: colors.working, borderColor: colors.working } : { borderColor: colors.borderStrong },
                    ]}
                  >
                    {done ? <Icon name="check" size={14} color={colors.base} /> : null}
                  </View>
                </Pressable>
              </View>
              {open === file.path ? <Diff id={id} file={file} comments={comments} setComments={setComments} /> : null}
            </View>
          );
        })}
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  flex: { flex: 1, minWidth: 0 },
  body: { paddingTop: 10, paddingBottom: 24 },
  pad: { padding: 10, alignItems: 'center' },
  pr: { marginHorizontal: 12, marginBottom: 8, padding: 14, borderRadius: 16, gap: 8 },
  prTitle: { fontSize: 17, lineHeight: 23, fontWeight: '600' },
  check: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  two: { flexDirection: 'row', gap: 8, marginTop: 4 },
  hint: { fontSize: 13, paddingHorizontal: 14, paddingVertical: 8 },
  file: { borderTopWidth: StyleSheet.hairlineWidth },
  fileHead: { flexDirection: 'row', alignItems: 'center' },
  fileName: { flex: 1, minWidth: 0, minHeight: 52, flexDirection: 'row', alignItems: 'center', gap: 10, paddingLeft: 14 },
  seen: { width: TOUCH + 6, height: TOUCH, alignItems: 'center', justifyContent: 'center' },
  circle: { width: 24, height: 24, borderRadius: 12, borderWidth: 2, alignItems: 'center', justifyContent: 'center' },
  line: { flexDirection: 'row', paddingVertical: 2, paddingRight: 10 },
  code: { fontFamily: MONO, fontSize: 12.5, lineHeight: 19 },
  no: { width: 40, textAlign: 'right', paddingRight: 8 },
  sign: { width: 14 },
  hunk: { fontFamily: MONO, fontSize: 11, paddingLeft: 54, paddingVertical: 4, borderTopWidth: StyleSheet.hairlineWidth },
  comment: { flexDirection: 'row', alignItems: 'center', gap: 8, marginHorizontal: 10, marginVertical: 5, padding: 10, borderRadius: 12 },
  form: { gap: 10, paddingHorizontal: 16, paddingBottom: 8 },
  area: { minHeight: 90, textAlignVertical: 'top' },
});
