import { router } from 'expo-router';
import { useCallback, useState } from 'react';
import { StyleSheet, View } from 'react-native';

import { SessionList } from '../../components/SessionList';
import { SessionView } from '../../components/SessionView';
import { Empty } from '../../components/ui';
import type { Session } from '../../lib/types';
import { prefs } from '../../platform/storage';
import { useKeyboardOpen } from '../../platform/viewport';
import { useApp } from '../../state/app';
import { useLayout } from '../../state/layout';
import { useLive } from '../../state/live';

const LAST_KEY = 'hangar.last';

/** The sessions. Turned, the last one he opened is beside them. */
export default function Home() {
  const { t, colors } = useApp();
  const live = useLive();
  const { wide } = useLayout();
  const keyboard = useKeyboardOpen();
  const [last, setLast] = useState(() => prefs.get(LAST_KEY));
  const shown = live.sessions.find((s) => s.id === last)?.id;

  const open = useCallback(
    (session: Session) => {
      if (session.shell) return router.push(`/terminal/${session.id}`);
      setLast(session.id);
      prefs.set(LAST_KEY, session.id);
      if (!wide) router.push(`/session/${session.id}`);
    },
    [wide],
  );

  return (
    <View style={[styles.fill, styles.row]}>
      <View style={wide ? [styles.side, { borderColor: colors.border }, keyboard && styles.away] : styles.fill}>
        <SessionList compact={wide} selected={wide ? shown : undefined} onOpen={open} />
      </View>
      {wide ? (
        <View style={styles.fill}>
          {shown ? <SessionView key={shown} id={shown} embedded /> : <Empty text={t.pickSession} />}
        </View>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1, minWidth: 0 },
  row: { flexDirection: 'row' },
  side: { width: 300, borderRightWidth: StyleSheet.hairlineWidth },
  /** With the keyboard up there is only room for what he is answering. */
  away: { display: 'none' },
});
