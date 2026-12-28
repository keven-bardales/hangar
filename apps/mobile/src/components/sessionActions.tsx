import { router } from 'expo-router';
import { useEffect, useState } from 'react';
import { StyleSheet, View } from 'react-native';

import type { Session } from '../lib/types';
import { useApp, useClient } from '../state/app';
import { useLive } from '../state/live';
import { sessionShown } from '../state/openSession';
import { useSheet } from '../state/sheet';
import { AgentControls } from './AgentControls';
import { Btn, Empty, Field } from './ui';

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

/** The sheet that stops an agent and changes how it works. */
export function useAgentControls() {
  const { t } = useApp();
  const sheet = useSheet();
  return (session: Session) =>
    sheet.open({
      title: t.agentControls,
      render: (close) => <AgentControls session={session} close={close} />,
    });
}

/** Opens an empty terminal in a session's folder, or in the home folder, saying how it goes. */
export function useNewTerminal() {
  const { t } = useApp();
  const sheet = useSheet();
  return (session?: string) =>
    sheet.open({ title: t.newTerminal, render: (close) => <NewTerminal session={session} close={close} /> });
}

function NewTerminal({ session, close }: { session?: string; close: () => void }) {
  const { t, hasLock } = useApp();
  const client = useClient();
  const { refresh } = useLive();
  const [error, setError] = useState('');
  useEffect(() => {
    if (!hasLock) return;
    (async () => {
      const made = await client.newTerminal(session);
      if (!(await sessionShown(client, made.session))) throw new Error(t.stillCreating);
      await refresh();
      close();
      router.push(`/terminal/${made.session}`);
    })().catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
    // Once: it opens a terminal each time it runs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  if (hasLock) return <Empty busy={!error} text={error || t.agentBusy} />;
  return (
    <View style={styles.form}>
      <Empty text={t.termLockWhy} />
      <Btn
        label={t.termLockGo}
        tone="primary"
        onPress={() => {
          close();
          router.push('/settings');
        }}
      />
    </View>
  );
}

/** What the desktop does to a session with a keystroke, as a sheet of taps. */
export function useSessionActions() {
  const { t } = useApp();
  const client = useClient();
  const sheet = useSheet();
  const { refresh, patch } = useLive();
  const openControls = useAgentControls();
  const openTerminal = useNewTerminal();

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

  return (session: Session, options: { inChat?: boolean; inTerminal?: boolean; onClosed?: () => void } = {}) =>
    sheet.open({
      title: session.title,
      actions: [
        ...(options.inChat || session.shell ? [] : [{ label: t.actOpen, icon: 'message' as const, onPress: () => router.push(`/session/${session.id}`) }]),
        ...(session.hasChat
          ? [{ label: t.agentControls, icon: 'sliders' as const, onPress: () => setTimeout(() => openControls(session), 50) }]
          : []),
        ...(options.inTerminal ? [] : [{ label: t.actTerminal, icon: 'terminal' as const, onPress: () => router.push(`/terminal/${session.id}`) }]),
        {
          label: t.actNewTerminal, icon: 'plus' as const,
          onPress: () => setTimeout(() => openTerminal(session.id), 50),
        },
        { label: t.actCode, icon: 'code' as const, onPress: () => router.push(`/code/${session.id}`) },
        { label: t.actChanges, icon: 'diff' as const, onPress: () => router.push(`/code/${session.id}?tab=changes`) },
        {
          label: session.state === 'paused' ? t.actResume : t.actPause, icon: session.state === 'paused' ? ('play' as const) : ('clock' as const),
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
          label: session.unread ? t.actRead : t.actUnread, icon: 'bell' as const,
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
                label: t.actWake, icon: 'play' as const,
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
          label: t.actRename, icon: 'rename' as const,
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
          label: t.actClose, icon: 'close' as const,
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
