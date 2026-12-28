import { useState } from 'react';
import { Linking, Platform, Pressable, StyleSheet, Text, View } from 'react-native';

import { size } from '../lib/files';
import type { DownloadFile } from '../lib/types';
import { handOver } from '../platform/handover';
import { useApp, useClient } from '../state/app';
import { Icon } from './Icon';

type Doing = { at: 'idle' | 'busy' } | { at: 'ready'; blob: Blob } | { at: 'failed'; why: string };

function DownloadRow({ id, file }: { id: string; file: DownloadFile }) {
  const { t, colors, lang } = useApp();
  const client = useClient();
  const [doing, setDoing] = useState<Doing>({ at: 'idle' });

  const give = async (blob: Blob) =>
    setDoing((await handOver(blob, file.name)) === 'again' ? { at: 'ready', blob } : { at: 'idle' });

  const take = async () => {
    if (doing.at === 'busy') return;
    if (doing.at === 'ready') return give(doing.blob);
    if (Platform.OS !== 'web') return void Linking.openURL(client.downloadUrl(id, file.path));
    setDoing({ at: 'busy' });
    try {
      await give(await client.download(id, file.path));
    } catch (e) {
      setDoing({ at: 'failed', why: e instanceof Error ? e.message : String(e) });
    }
  };

  const says =
    doing.at === 'busy'
      ? t.downloading
      : doing.at === 'ready'
        ? t.downloadReady
        : doing.at === 'failed'
          ? doing.why
          : size(file.bytes, lang);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={t.download(file.name)}
      accessibilityState={{ busy: doing.at === 'busy' }}
      onPress={() => void take()}
      style={({ pressed }) => [
        styles.row,
        { backgroundColor: pressed ? colors.hover : doing.at === 'ready' ? colors.accentSoft : colors.panel },
      ]}
    >
      <Icon name="file" size={20} color={colors.textSecondary} />
      <View style={styles.words}>
        <Text numberOfLines={2} style={[styles.name, { color: colors.text }]}>
          {file.name}
        </Text>
        <Text numberOfLines={2} style={{ color: doing.at === 'failed' ? colors.danger : colors.textSecondary, fontSize: 13 }}>
          {says}
        </Text>
      </View>
      <Icon name="arrow-down" size={18} color={colors.accent} />
    </Pressable>
  );
}

/** Files of the computer he can keep or send on, each one a tap. */
export function Downloads({ id, files }: { id: string; files: DownloadFile[] }) {
  return files.map((file) => <DownloadRow key={file.path} id={id} file={file} />);
}

const styles = StyleSheet.create({
  row: {
    minHeight: 58,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 12,
    marginHorizontal: 12,
    marginVertical: 4,
    paddingHorizontal: 14,
    paddingVertical: 8,
    borderRadius: 16,
  },
  words: { flex: 1, minWidth: 0, gap: 1 },
  name: { fontSize: 15, lineHeight: 20, fontWeight: '600' },
});
