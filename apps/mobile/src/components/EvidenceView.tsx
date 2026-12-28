import { router } from 'expo-router';
import { useState } from 'react';
import {
  Image,
  Linking,
  Modal,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
  type LayoutChangeEvent,
} from 'react-native';

import { IN_LIST, ON_SCREEN, sized } from '../lib/api';
import type { ChangesReply } from '../lib/types';
import { useApp } from '../state/app';
import { useLayout } from '../state/layout';
import type { Evidence, EvidenceItem, Read } from '../state/session';
import { Downloads } from './Downloads';
import { Icon } from './Icon';
import { Btn, Empty, IconBtn, SectionTitle, Strip } from './ui';
import { Video } from './Video';

/** Drawn at first. Each one is a whole screenshot over mobile data. */
const FIRST = 12;
const COLUMN = 170;

interface Props {
  id: string;
  evidence: Read<Evidence>;
  changes: ChangesReply | null;
  /** Starts a message about one of them. */
  onComment(name: string): void;
}

function Viewer({ items, start, close, onComment }: { items: EvidenceItem[]; start: number; close: () => void; onComment: Props['onComment'] }) {
  const { t } = useApp();
  const layout = useLayout();
  const { width } = useWindowDimensions();
  const [at, setAt] = useState(start);
  const [height, setHeight] = useState(0);
  const item = items[at];
  return (
    <Modal visible animationType="fade" onRequestClose={close}>
      <View style={[styles.viewer, { paddingTop: layout.top, paddingBottom: layout.bottom }]}>
        <View style={[styles.viewerBar, { paddingLeft: layout.left, paddingRight: layout.right }]}>
          <IconBtn icon="close" label={t.closeViewer} color="#fff" onPress={close} />
          <Text numberOfLines={1} style={styles.viewerName}>
            {item.name}
          </Text>
          <IconBtn icon="external" label={t.openOriginal} color="#fff" onPress={() => void Linking.openURL(item.url)} />
          <IconBtn
            icon="message"
            label={t.askAboutThis}
            color="#fff"
            onPress={() => {
              close();
              onComment(item.name);
            }}
          />
        </View>
        <ScrollView
          horizontal
          pagingEnabled
          contentOffset={{ x: start * width, y: 0 }}
          ref={(node) => {
            // The web build does not know `contentOffset`.
            if (node && !height) node.scrollTo({ x: start * width, animated: false });
          }}
          onLayout={(event: LayoutChangeEvent) => setHeight(event.nativeEvent.layout.height)}
          onScroll={(event) => {
            const next = Math.round(event.nativeEvent.contentOffset.x / width);
            if (next !== at && items[next]) setAt(next);
          }}
          scrollEventThrottle={64}
          style={styles.fill}
        >
          {items.map((one, i) => (
            <View key={one.path} style={{ width, height: height || undefined }}>
              {Math.abs(i - at) > 1 ? null : one.kind === 'video' ? (
                <Video url={one.url} />
              ) : (
                <>
                  {/* The copy the list already loaded shows while the sharp one arrives. */}
                  <Image source={{ uri: sized(one.url, IN_LIST) }} resizeMode="contain" style={StyleSheet.absoluteFill} />
                  <Image
                    accessibilityLabel={one.name}
                    source={{ uri: sized(one.url, ON_SCREEN) }}
                    resizeMode="contain"
                    style={styles.fill}
                  />
                </>
              )}
            </View>
          ))}
        </ScrollView>
        {items.length > 1 ? <Text style={styles.viewerCount}>{at + 1 + ' / ' + items.length}</Text> : null}
      </View>
    </Modal>
  );
}

/** What the session produced: screenshots, videos, PDFs, artifacts and the documents it wrote. */
export function EvidenceView({ id, evidence, changes, onComment }: Props) {
  const { t, colors } = useApp();
  const [viewing, setViewing] = useState<number | null>(null);
  const [all, setAll] = useState(false);
  const [width, setWidth] = useState(0);
  const items = evidence.found?.items ?? [];
  const media = items.filter((item) => item.kind !== 'pdf');
  const pdfs = items.filter((item) => item.kind === 'pdf');
  const artifacts = evidence.found?.artifacts ?? [];
  const docs = (changes?.files ?? []).filter((file) => /\.mdx?$/i.test(file.path) && file.status !== 'D');
  const downloads = evidence.found?.downloads ?? [];
  const nothing = !items.length && !artifacts.length && !docs.length && !downloads.length;
  const columns = Math.max(2, Math.floor(width / COLUMN));
  // Rounded down: a fraction too wide drops the last column to the next row.
  const cell = width ? Math.floor((width - 25 - 10 * (columns - 1)) / columns) : 0;

  return (
    <ScrollView onLayout={(event) => setWidth(event.nativeEvent.layout.width)} contentContainerStyle={styles.body}>
      {nothing ? (
        <Empty
          busy={!evidence.found && !evidence.error}
          text={evidence.error || (evidence.found ? t.noEvidence : t.reading)}
        />
      ) : null}
      <View style={styles.grid}>
        {(all ? media : media.slice(0, FIRST)).map((item, i) => (
          <Pressable
            key={item.path}
            accessibilityRole="imagebutton"
            accessibilityLabel={item.name}
            onPress={() => setViewing(i)}
            style={{ width: cell }}
          >
            <View style={[styles.thumb, { height: cell * 0.75, backgroundColor: colors.panel, borderColor: colors.border }]}>
              {item.kind === 'video' ? (
                <>
                  <Video url={item.url} still />
                  <View style={styles.playAt}>
                    <View style={styles.play}>
                      <Icon name="play" size={20} color="#fff" />
                    </View>
                  </View>
                </>
              ) : (
                <Image source={{ uri: sized(item.url, IN_LIST) }} resizeMode="cover" style={styles.fill} />
              )}
            </View>
            <Text numberOfLines={1} style={{ color: colors.textSecondary, fontSize: 13, marginTop: 5 }}>
              {item.name}
            </Text>
          </Pressable>
        ))}
      </View>
      {!all && media.length > FIRST ? (
        <View style={styles.more}>
          <Btn small label={t.showAll(media.length)} onPress={() => setAll(true)} />
        </View>
      ) : null}
      {artifacts.map((link) => (
        <Strip key={link.url} icon="globe" label={link.label} onPress={() => void Linking.openURL(link.url)} />
      ))}
      {pdfs.map((item) => (
        <Strip key={item.path} icon="file" label={item.name} onPress={() => void Linking.openURL(item.url)} />
      ))}
      {docs.map((file) => (
        <Strip
          key={file.path}
          icon="file"
          label={file.path.split('/').pop() ?? file.path}
          onPress={() => router.push({ pathname: '/file/[id]', params: { id, path: file.path } })}
        />
      ))}
      {downloads.length ? <SectionTitle text={t.downloads} /> : null}
      <Downloads id={id} files={downloads} />
      {viewing !== null && media[viewing] ? (
        <Viewer items={media} start={viewing} close={() => setViewing(null)} onComment={onComment} />
      ) : null}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  body: { paddingTop: 12, paddingBottom: 24 },
  grid: { flexDirection: 'row', flexWrap: 'wrap', gap: 10, paddingHorizontal: 12, marginBottom: 10 },
  thumb: { borderRadius: 12, borderWidth: StyleSheet.hairlineWidth, overflow: 'hidden' },
  playAt: { ...StyleSheet.absoluteFill, alignItems: 'center', justifyContent: 'center' },
  play: { width: 46, height: 46, borderRadius: 23, backgroundColor: '#000B', alignItems: 'center', justifyContent: 'center' },
  more: { alignItems: 'center', paddingBottom: 10 },
  viewer: { flex: 1, backgroundColor: '#000' },
  viewerBar: { flexDirection: 'row', alignItems: 'center' },
  viewerName: { flex: 1, color: '#fff', textAlign: 'center', fontSize: 14, fontWeight: '600' },
  viewerCount: { color: '#BBB', textAlign: 'center', fontSize: 13, paddingTop: 4 },
});
