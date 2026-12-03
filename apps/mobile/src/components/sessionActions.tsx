import { router } from 'expo-router';
import { useState } from 'react';
import { StyleSheet, View } from 'react-native';

import type { Session } from '../lib/types';
import { useApp, useClient } from '../state/app';
import { useLive } from '../state/live';
import { useSheet } from '../state/sheet';
import { Btn, Field } from './ui';

function RenameForm({ session, close }: { session: Session; close: () => void }) {
  const { t } = useApp();
  const client = useClient();
  const { refresh } = useLive();
  const [name, setName] = useState(session.title);
  const save = async (value: string) => {
    close();
    try {
      await client.rename(session.id, value.trim());
    } catch {
      // The poll shows the name the server kept.
    }
    void refresh();
  };
  return (
    <View style={styles.form}>
      <Field value={name} onChangeText={setName} autoFocus onSubmitEditing={() => save(name)} />
      <Btn label={t.renameSave} tone="primary" onPress={() => save(name)} />
      <Btn label={t.renameAuto} tone="quiet" onPress={() => save('')} />
    </View>
  );
}

/** What the desktop does to a session with a keystroke, as a sheet of taps. */
export function useSessionActions() {
  const { t } = useApp();
  const client = useClient();
  const sheet = useSheet();
  const { refresh, patch } = useLive();

  const askClose = (session: Session, after?: () => void) =>
    sheet.open({
      title: t.closeTitle(session.title),
      actions: [
        { label: t.closeWarn, tone: 'off' },
        {
          label: t.closeYes,
          tone: 'danger',
          onPress: async () => {
            try {
              await client.close(session.id);
            } catch {
              // The list shows whether it closed.
            }
            after?.();
            void refresh();
          },
        },
        { label: t.no },
      ],
    });

  return (session: Session, options: { inChat?: boolean; onClosed?: () => void } = {}) =>
    sheet.open({
      title: session.title,
      actions: [
        ...(options.inChat ? [] : [{ label: t.actOpen, onPress: () => router.push(`/session/${session.id}`) }]),
        { label: t.actTerminal, onPress: () => router.push(`/terminal/${session.id}`) },
        { label: t.actCode, onPress: () => router.push(`/code/${session.id}`) },
        { label: t.actChanges, onPress: () => router.push(`/code/${session.id}?tab=changes`) },
        {
          label: session.state === 'paused' ? t.actResume : t.actPause,
          onPress: async () => {
            try {
              await client.pause(session.id, session.state !== 'paused');
            } catch {
              // The poll shows the real state.
            }
            void refresh();
          },
        },
        {
          label: session.unread ? t.actRead : t.actUnread,
          onPress: async () => {
            patch(session.id, { unread: !session.unread });
            try {
              await client.unread(session.id, !session.unread);
            } catch {
              void refresh();
            }
          },
        },
        ...(session.asleep
          ? [
              {
                label: t.actWake,
                onPress: async () => {
                  try {
                    await client.wake(session.id);
                  } catch {
                    // The poll shows whether it woke.
                  }
                  void refresh();
                },
              },
            ]
          : []),
        {
          label: t.actRename,
          onPress: () =>
            setTimeout(
              () =>
                sheet.open({
                  title: t.renameTitle,
                  render: (close) => <RenameForm session={session} close={close} />,
                }),
              50,
            ),
        },
        {
          label: t.actClose,
          tone: 'danger' as const,
          onPress: () => setTimeout(() => askClose(session, options.onClosed), 50),
        },
        { label: t.cancel, tone: 'off' as const, onPress: () => {} },
      ],
    });
}

const styles = StyleSheet.create({
  form: { gap: 8, paddingHorizontal: 16, paddingBottom: 8 },
});
