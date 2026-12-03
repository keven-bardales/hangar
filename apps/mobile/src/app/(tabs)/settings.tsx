import { router, useFocusEffect } from 'expo-router';
import { useCallback, useState } from 'react';
import { ScrollView, StyleSheet, Switch, Text, View } from 'react-native';

import { Btn, Header, Row, SectionTitle } from '../../components/ui';
import { when } from '../../lib/format';
import type { Device, InfoReply } from '../../lib/types';
import { alertBlocked, alertOn, setAlert } from '../../platform/alerts';
import { useApp, useClient } from '../../state/app';
import { useLive } from '../../state/live';
import { useSheet } from '../../state/sheet';

export default function Settings() {
  const app = useApp();
  const { t, colors, lang, server, servers } = app;
  const client = useClient();
  const live = useLive();
  const sheet = useSheet();
  const [devices, setDevices] = useState<Device[] | null>(null);
  const [devicesError, setDevicesError] = useState(false);
  const [info, setInfo] = useState<InfoReply | null>(null);
  const [ring, setRing] = useState(alertOn());

  const load = useCallback(async () => {
    try {
      setDevices(await client.devices());
      setDevicesError(false);
    } catch {
      setDevicesError(true);
    }
    try {
      setInfo(await client.info());
    } catch {
      setInfo(null);
    }
  }, [client]);

  useFocusEffect(
    useCallback(() => {
      live.setScreen('other');
      void load();
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [load]),
  );

  const revoke = (device: Device) =>
    sheet.open({
      title: device.current ? t.disconnectThis : t.disconnect + ': ' + device.name,
      actions: [
        {
          label: t.disconnect,
          tone: 'danger',
          onPress: async () => {
            if (device.current) {
              await app.disconnectThis();
              return;
            }
            try {
              await client.revoke(device.id);
            } catch {
              // The list read below shows whether it went.
            }
            void load();
          },
        },
        { label: t.cancel, tone: 'off', onPress: () => {} },
      ],
    });

  return (
    <View style={[styles.fill, { backgroundColor: colors.base }]}>
      <Header back={false} title={t.settingsTitle} sub={server?.base} />
      <ScrollView contentContainerStyle={styles.body}>
        <SectionTitle text={t.servers} />
        {servers.map((s) => (
          <Row
            key={s.id}
            icon={s.id === server?.id ? '●' : '○'}
            iconColor={s.id === server?.id ? colors.working : undefined}
            title={s.host}
            detail={s.base}
            marks={s.id === server?.id ? [t.serverActive] : []}
            onPress={() =>
              sheet.open({
                title: s.host,
                actions: [
                  ...(s.id === server?.id ? [] : [{ label: t.serverUse, onPress: () => void app.switchTo(s.id) }]),
                  { label: t.serverForget, tone: 'danger' as const, onPress: () => void app.forget(s.id) },
                  { label: t.cancel, tone: 'off' as const, onPress: () => {} },
                ],
              })
            }
          />
        ))}
        <View style={styles.pad}>
          <Btn label={t.serverAdd} onPress={() => router.push('/pair?add=1')} />
        </View>

        <SectionTitle text={t.devices} />
        {devicesError ? (
          <Text style={[styles.text, { color: colors.textSecondary }]}>{t.devicesFailed}</Text>
        ) : null}
        {(devices ?? []).map((d) => (
          <Row
            key={d.id}
            icon={d.current ? '●' : '·'}
            iconColor={d.current ? colors.accent : undefined}
            title={d.name}
            detail={t.lastSeen(when(d.last_seen, lang))}
            marks={d.current ? [t.thisDevice] : []}
            onPress={() => revoke(d)}
          />
        ))}
        <View style={styles.pad}>
          <Btn label={t.disconnectThis} tone="danger" onPress={() => void app.disconnectThis()} />
        </View>

        <SectionTitle text={t.alerts} />
        <View style={[styles.switchRow, { borderBottomColor: colors.border }]}>
          <Text style={[styles.text, styles.flex, { color: colors.text }]}>{t.alertsOn}</Text>
          <Switch
            value={ring}
            onValueChange={async (on) => setRing(await setAlert(on))}
            accessibilityLabel={t.alerts}
          />
        </View>
        {alertBlocked() ? (
          <Text style={[styles.text, { color: colors.danger }]}>{t.alertsBlocked}</Text>
        ) : null}

        <SectionTitle text={t.about} />
        <Text style={[styles.text, { color: colors.textSecondary }]}>
          {info ? t.hangarVersion(info.version, info.host) : server?.base}
        </Text>
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  body: { paddingBottom: 40 },
  pad: { padding: 12 },
  text: { fontSize: 14, paddingHorizontal: 14, paddingVertical: 6, lineHeight: 20 },
  flex: { flex: 1 },
  switchRow: {
    flexDirection: 'row',
    alignItems: 'center',
    paddingRight: 14,
    borderBottomWidth: StyleSheet.hairlineWidth,
  },
});
