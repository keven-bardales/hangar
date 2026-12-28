// The box he writes in. It keeps its text, its attachment and dictation to itself, so a
// keystroke draws this and not the conversation above it.
import { useFocusEffect } from 'expo-router';
import { memo, useCallback, useRef, useState } from 'react';
import { FlatList, Platform, Pressable, StyleSheet, Text, TextInput, View, type TextInputInstance } from 'react-native';

import type { Command, Session } from '../lib/types';
import { MAX_FILE_BYTES, pickFile, pickPhoto, TooBig, type Picked } from '../platform/attach';
import { useKeyboardOpen } from '../platform/viewport';
import { useApp, useClient } from '../state/app';
import { draftOf, setDraft, useDraft } from '../state/draft';
import { useLayout } from '../state/layout';
import { useSheet } from '../state/sheet';
import { useDictation } from '../state/useDictation';
import { DictationBar } from './DictationBar';
import { useAgentControls } from './sessionActions';
import { Icon } from './Icon';
import { Empty, Field, IconBtn, Row, TOUCH } from './ui';

/** One line of the message box. It grows with what he writes, up to INPUT_MAX. */
const LINE = 40;
const INPUT_MAX = 160;

export interface Attachment extends Picked {
  kind: 'image' | 'file';
}

function CommandsList({ id, onPick }: { id: string; onPick: (name: string) => void }) {
  const { t, colors } = useApp();
  const client = useClient();
  const [all, setAll] = useState<Command[] | null>(null);
  const [needle, setNeedle] = useState('');
  useFocusEffect(
    useCallback(() => {
      client.commands(id).then(
        (reply) => setAll(reply.commands),
        () => setAll([]),
      );
    }, [client, id]),
  );
  const shown = (all ?? []).filter((c) => !needle || (c.name + ' ' + c.what).toLowerCase().includes(needle.toLowerCase()));
  return (
    <View style={styles.commands}>
      <View style={styles.pad}>
        <Field value={needle} onChangeText={setNeedle} placeholder={t.filter} />
      </View>
      {all === null ? <Empty busy text={t.reading} /> : null}
      <FlatList
        data={shown}
        keyExtractor={(c) => c.where + c.name}
        keyboardShouldPersistTaps="handled"
        renderItem={({ item }) => (
          <Row title={'/' + item.name} detail={item.what} marks={[item.where]} onPress={() => onPick(item.name)} />
        )}
        ListEmptyComponent={all ? <Empty text={t.noResults} /> : undefined}
        style={{ backgroundColor: colors.elevated }}
      />
    </View>
  );
}

export function FileName({ name }: { name: string }) {
  const { colors } = useApp();
  return (
    <View style={styles.fileName}>
      <Icon name="paperclip" size={15} color={colors.textSecondary} />
      <Text numberOfLines={1} style={[styles.flex, { color: colors.text, fontSize: 14 }]}>
        {name}
      </Text>
    </View>
  );
}

interface Props {
  id: string;
  session?: Session;
  /** The computer can turn a recording into text. */
  dictation: boolean;
  onSend(words: string, attachment: Attachment | null): void;
  onNote(text: string): void;
}

export const Composer = memo(function Composer({ id, session, dictation, onSend, onNote }: Props) {
  const { t, colors } = useApp();
  const sheet = useSheet();
  const client = useClient();
  const openControls = useAgentControls();
  const working = session?.state === 'working';
  const layout = useLayout();
  const keyboard = useKeyboardOpen();
  const text = useDraft(id);
  const [attachment, setAttachment] = useState<Attachment | null>(null);
  const [inputHeight, setInputHeight] = useState(LINE);
  const input = useRef<TextInputInstance>(null);
  const setText = useCallback((value: string) => setDraft(id, value), [id]);
  const hearing = useDictation(dictation, useCallback(() => draftOf(id), [id]), setText, onNote);
  const canSend = !!text.trim() || !!attachment;

  const send = () => {
    // Words still on their way would land in the box after this one went.
    if (!canSend || hearing.state !== 'off') return;
    onSend(text.trim(), attachment);
    setText('');
    setInputHeight(LINE);
    setAttachment(null);
  };

  const takeFile = async (pick: () => Promise<Picked | null>, kind: Attachment['kind']) => {
    try {
      const found = await pick();
      if (found) setAttachment({ ...found, kind });
    } catch (e) {
      onNote(e instanceof TooBig ? t.tooBig : kind === 'image' ? t.imageFailed(String(e)) : t.uploadFailed(String(e)));
    }
  };

  const openAttach = () =>
    sheet.open({
      title: t.attachTitle,
      actions: [
        // What he asks for most, here so it takes no room from the conversation.
        ...(working ? t.quickBusy : t.quick).map((words) => ({
          label: words,
          icon: 'message' as const,
          onPress: () => onSend(words, null),
        })),
        { label: t.attachPhoto, icon: 'image' as const, onPress: () => void takeFile(() => pickPhoto(false), 'image') },
        ...(Platform.OS !== 'web'
          ? [{ label: t.attachCamera, icon: 'image' as const, onPress: () => void takeFile(() => pickPhoto(true), 'image') }]
          : []),
        {
          label: t.attachFile, icon: 'paperclip' as const,
          detail: Math.round(MAX_FILE_BYTES / 1024 / 1024) + ' MB',
          onPress: () => void takeFile(pickFile, 'file'),
        },
        {
          label: t.attachCommand, icon: 'terminal' as const,
          onPress: () =>
            setTimeout(
              () =>
                sheet.open({
                  title: t.commandsTitle,
                  render: (close) => (
                    <CommandsList
                      id={id}
                      onPick={(name) => {
                        close();
                        setText('/' + name + ' ' + draftOf(id).replace(/^\/\S*\s*/, ''));
                      }}
                    />
                  ),
                }),
              50,
            ),
        },
        ...(session?.hasChat
          ? [{ label: t.agentControls, icon: 'sliders' as const, onPress: () => setTimeout(() => openControls(session), 50) }]
          : []),
        { label: t.cancel, tone: 'off', onPress: () => {} },
      ],
    });

  const stop = () =>
    client.key(id, 'esc').catch((e: unknown) => onNote(t.keyFailed(e instanceof Error ? e.message : String(e))));

  const dictateNow = () => {
    if (hearing.can) {
      hearing.start();
      return;
    }
    input.current?.focus();
    onNote(t.dictateKeyboard);
  };

  return (
    <>
      {hearing.state === 'off' ? null : (
        <DictationBar state={hearing.state} onStop={hearing.stop} onCancel={hearing.cancel} />
      )}
      {attachment ? (
        <View style={[styles.attached, { borderColor: colors.border }]}>
          <FileName name={attachment.name} />
          <IconBtn icon="close" label={t.cancel} onPress={() => setAttachment(null)} />
        </View>
      ) : null}
      <View style={[styles.composer, { paddingBottom: keyboard ? 6 : layout.bottom }]}>
      <View style={[styles.box, { backgroundColor: colors.elevated, borderColor: colors.border }]}>
        <IconBtn icon="plus" label={t.attach} onPress={openAttach} />
        <TextInput
          ref={input}
          value={text}
          onChangeText={(value) => {
            setText(value);
            if (!value) setInputHeight(LINE);
          }}
          placeholder={t.saySomething}
          placeholderTextColor={colors.textTertiary}
          multiline
          accessibilityLabel={t.saySomething}
          onContentSizeChange={(event) =>
            setInputHeight(Math.min(INPUT_MAX, Math.max(LINE, Math.ceil(event.nativeEvent.contentSize.height))))
          }
          style={[styles.input, { color: colors.text, height: inputHeight }]}
          onKeyPress={(event) => {
            const key = event.nativeEvent as unknown as { key: string; ctrlKey?: boolean; metaKey?: boolean };
            if (key.key === 'Enter' && (key.ctrlKey || key.metaKey)) {
              (event as unknown as { preventDefault?: () => void }).preventDefault?.();
              send();
            }
          }}
        />
        {hearing.state === 'off' ? (
          <IconBtn icon="mic" label={t.dictate} onPress={dictateNow} />
        ) : null}
        {canSend ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t.send}
          disabled={!canSend}
          onPress={send}
          style={styles.send}
        >
          <View style={[styles.sendDot, { backgroundColor: canSend ? colors.accent : colors.selected }]}>
            <Icon name="arrow-up" color={canSend ? colors.onAccent : colors.textTertiary} />
          </View>
        </Pressable>
        ) : working ? (
          <IconBtn icon="stop" label={t.agentStop} color={colors.danger} onPress={() => void stop()} />
        ) : null}
      </View>
    </View>
    </>
  );
});

const styles = StyleSheet.create({
  flex: { flex: 1 },
  pad: { padding: 10, alignItems: 'center' },
  commands: { height: 420 },
  fileName: { flex: 1, flexDirection: 'row', alignItems: 'center', gap: 8 },
  attached: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: 12, borderTopWidth: 1 },
  composer: { paddingHorizontal: 8, paddingTop: 4 },
  box: { flexDirection: 'row', alignItems: 'flex-end', borderWidth: 1, borderRadius: 22 },
  input: {
    flex: 1,
    minWidth: 0,
    paddingHorizontal: 4,
    paddingVertical: 9,
    fontSize: 16,
    lineHeight: 22,
    // The box around it shows the focus.
    ...(Platform.OS === 'web' ? ({ outlineStyle: 'none' } as object) : null),
  },
  send: { width: TOUCH, height: 42, alignItems: 'center', justifyContent: 'center' },
  sendDot: { width: 34, height: 34, borderRadius: 17, alignItems: 'center', justifyContent: 'center' },
});
