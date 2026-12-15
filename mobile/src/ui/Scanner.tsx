// Scans the QR code the computer shows. The first code ends the scan: it goes
// to the app once, then the scanner closes.
import React, { useCallback, useEffect, useRef, useState } from "react";
import { Linking, StyleSheet, TextInput, View } from "react-native";
import { Camera, isScannedCode, useCameraDevice, useCameraPermission, useObjectOutput, type ScannedObject } from "react-native-vision-camera";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import type { App } from "../state/app";
import { Button, T } from "./parts";
import { color, radius, space } from "./theme";

const TYPES: ["qr"] = ["qr"];

export function Scanner({ app, onClose }: { app: App; onClose(): void }) {
  const inset = useSafeAreaInsets();
  const { hasPermission, canRequestPermission, requestPermission } = useCameraPermission();
  const device = useCameraDevice("back");
  const done = useRef(false);
  const [link, setLink] = useState("");

  useEffect(() => {
    if (!hasPermission && canRequestPermission) requestPermission().catch(() => {});
    // Ask once, when the scanner opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const use = useCallback(
    (text: string) => {
      if (done.current) return;
      done.current = true;
      app.useScannedLink(text);
      onClose();
    },
    [app, onClose],
  );

  const onObjectsScanned = useCallback(
    (objects: ScannedObject[]) => {
      for (const o of objects) {
        if (isScannedCode(o) && o.value) {
          use(o.value);
          return;
        }
      }
    },
    [use],
  );
  const output = useObjectOutput({ types: TYPES, onObjectsScanned });

  return (
    <View style={s.fill} accessibilityViewIsModal>
      {hasPermission ? (
        device ? (
          <Camera style={s.fill} device={device} isActive outputs={[output]} />
        ) : (
          <View style={s.center}>
            <T style={s.msg}>No camera found on this phone.</T>
          </View>
        )
      ) : (
        <View style={s.center}>
          <T style={s.msg}>Plutos needs the camera to scan the code. Allow it in Settings.</T>
          <Button kind="primary" label="Open Settings" onPress={() => Linking.openSettings().catch(() => {})} />
        </View>
      )}
      <View style={[s.bar, { paddingTop: inset.top + space.m, paddingBottom: inset.bottom + space.m }]} pointerEvents="box-none">
        {hasPermission && <T style={s.hint}>Point the camera at the code on your computer.</T>}
        {__DEV__ && (
          <View style={s.paste}>
            <TextInput
              style={s.input}
              value={link}
              onChangeText={setLink}
              placeholder="Paste a link"
              placeholderTextColor={color.grey}
              accessibilityLabel="Paste a link"
              autoCapitalize="none"
              autoCorrect={false}
            />
            <Button kind="soft" small label="Use this link" onPress={() => link.trim() && use(link)} />
          </View>
        )}
        <Button kind="outline" label="Cancel" onPress={onClose} />
      </View>
    </View>
  );
}

const s = StyleSheet.create({
  fill: { ...StyleSheet.absoluteFill, backgroundColor: color.boot },
  center: { flex: 1, alignItems: "center", justifyContent: "center", gap: 18, paddingHorizontal: space.xxl },
  msg: { textAlign: "center" },
  bar: { position: "absolute", left: 0, right: 0, bottom: 0, gap: 12, paddingHorizontal: space.xxl, backgroundColor: "rgba(0,0,0,0.45)" },
  hint: { textAlign: "center" },
  paste: { gap: 8 },
  input: { minHeight: 48, borderRadius: radius.field, borderWidth: 1, borderColor: color.lineStrong, paddingHorizontal: 14, color: color.ice },
});
