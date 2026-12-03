import { CameraView, useCameraPermissions } from 'expo-camera';
import { Redirect, router, useLocalSearchParams } from 'expo-router';
import { useRef, useState } from 'react';
import { Image, KeyboardAvoidingView, Platform, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Btn, Empty, Field, Note } from '../components/ui';
import { parseLink } from '../lib/pairing';
import { useApp } from '../state/app';

const LOGO = require('../../assets/icon.png');

function Scanner({ onLink, onCancel }: { onLink: (text: string) => void; onCancel: () => void }) {
  const { t, colors } = useApp();
  const [permission, requestPermission] = useCameraPermissions();
  const seen = useRef(false);
  if (!permission) return <Empty busy text={t.reading} />;
  if (!permission.granted) {
    return (
      <View style={styles.gap}>
        <Text style={{ color: colors.textSecondary }}>{t.pairCameraDenied}</Text>
        {permission.canAskAgain ? <Btn label={t.pairCameraAsk} onPress={requestPermission} /> : null}
        <Btn label={t.pairCancel} tone="quiet" onPress={onCancel} />
      </View>
    );
  }
  return (
    <View style={styles.gap}>
      <Text style={{ color: colors.textSecondary }}>{t.pairScanning}</Text>
      <CameraView
        style={styles.camera}
        facing="back"
        barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
        onBarcodeScanned={({ data }) => {
          if (seen.current) return;
          seen.current = true;
          onLink(data);
        }}
      />
      <Btn label={t.pairCancel} tone="quiet" onPress={onCancel} />
    </View>
  );
}

export default function Pair() {
  const app = useApp();
  const { t, colors, server, pairNote, linkPairing } = app;
  const insets = useSafeAreaInsets();
  const params = useLocalSearchParams<{ add?: string }>();
  const adding = params.add === '1';
  const [base, setBase] = useState(
    process.env.EXPO_PUBLIC_HANGAR_BASE ??
      (Platform.OS === 'web' && typeof window !== 'undefined' ? window.location.origin : ''),
  );
  const [code, setCode] = useState(process.env.EXPO_PUBLIC_HANGAR_CODE ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [scanning, setScanning] = useState(false);

  if (server && !adding && !busy) return <Redirect href="/" />;

  const done = () => {
    if (router.canGoBack()) router.back();
    router.replace('/');
  };

  const connect = async () => {
    setError('');
    // A whole link pasted into the address box pairs from it directly.
    const pasted = parseLink(base);
    setBusy(true);
    try {
      if (pasted) await app.pairLink(pasted);
      else await app.pairManual(base, code);
      done();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const scanned = async (text: string) => {
    setScanning(false);
    const link = parseLink(text);
    if (!link) {
      setError(t.pairNotLink);
      return;
    }
    setBusy(true);
    setError('');
    try {
      await app.pairLink(link);
      done();
    } catch (e) {
      setError(t.pairFailed(e instanceof Error ? e.message : String(e)));
    } finally {
      setBusy(false);
    }
  };

  return (
    <KeyboardAvoidingView
      behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      style={[styles.fill, { backgroundColor: colors.base }]}
    >
      <ScrollView
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={[styles.body, { paddingTop: insets.top + 24, paddingBottom: insets.bottom + 24 }]}
      >
        <Image source={LOGO} style={styles.logo} accessibilityIgnoresInvertColors />
        <Text style={[styles.title, { color: colors.text }]}>{t.pairTitle}</Text>
        <Text style={[styles.intro, { color: colors.textSecondary }]}>{t.pairIntro}</Text>
        <Note text={pairNote} tone="danger" />
        {linkPairing.busy ? <Empty busy text={t.pairBusy} /> : null}
        <Note text={linkPairing.error || error} tone="danger" />
        {scanning ? (
          <Scanner onLink={scanned} onCancel={() => setScanning(false)} />
        ) : (
          <View style={styles.gap}>
            {Platform.OS !== 'web' ? (
              <Btn label={t.pairScan} tone="primary" onPress={() => setScanning(true)} />
            ) : null}
            <Text style={[styles.label, { color: colors.textSecondary }]}>{t.pairBase}</Text>
            <Field
              value={base}
              onChangeText={setBase}
              placeholder={t.pairBaseHint}
              keyboardType="url"
              inputMode="url"
              accessibilityLabel={t.pairBase}
            />
            <Text style={[styles.label, { color: colors.textSecondary }]}>{t.pairCode}</Text>
            <Field
              value={code}
              onChangeText={setCode}
              accessibilityLabel={t.pairCode}
              onSubmitEditing={connect}
              style={styles.code}
            />
            <Btn
              label={busy ? t.pairBusy : t.pairGo}
              tone={Platform.OS === 'web' ? 'primary' : 'plain'}
              disabled={busy || !base.trim() || (!code.trim() && !parseLink(base))}
              onPress={connect}
            />
            {adding ? <Btn label={t.pairCancel} tone="quiet" onPress={done} /> : null}
          </View>
        )}
      </ScrollView>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  body: { paddingHorizontal: 20, gap: 12, maxWidth: 520, width: '100%', alignSelf: 'center' },
  logo: { width: 72, height: 72, borderRadius: 16, alignSelf: 'center' },
  title: { fontSize: 24, fontWeight: '700', textAlign: 'center' },
  intro: { fontSize: 15, lineHeight: 22, textAlign: 'center' },
  label: { fontSize: 13, fontWeight: '600', marginTop: 6 },
  gap: { gap: 10 },
  camera: { width: '100%', aspectRatio: 1, borderRadius: 12, overflow: 'hidden' },
  code: { fontSize: 22, letterSpacing: 4, textAlign: 'center' },
});
