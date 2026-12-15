import React, { useEffect } from "react";
import { AppState as Lifecycle, StatusBar, StyleSheet, View } from "react-native";
import type { App } from "../state/app";
import { Main } from "./Main";
import { Invite, PairFailed, Pairing } from "./Pairing";
import { Removed } from "./Removed";
import { color } from "./theme";
import { useAppState } from "./useApp";
import { Welcome } from "./Welcome";

/** The whole app: one screen for each of the app's boot states. */
export function Root({ app, onScan }: { app: App; onScan?: () => void }) {
  const state = useAppState(app);
  useEffect(() => {
    // Coming back to the front: reconnect now rather than at the next retry.
    const sub = Lifecycle.addEventListener("change", (s) => s === "active" && app.wake());
    return () => sub.remove();
  }, [app]);
  const b = state.boot;
  let screen: React.ReactNode;
  switch (b.name) {
    case "loading":
      screen = <View style={s.fill} accessible accessibilityLabel="Loading" accessibilityState={{ busy: true }} />;
      break;
    case "welcome":
      screen = <Welcome app={app} state={state} onScan={onScan} />;
      break;
    case "invite":
      screen = <Invite app={app} state={state} />;
      break;
    case "pairing":
      screen = <Pairing app={app} state={state} />;
      break;
    case "pair-failed":
      screen = <PairFailed app={app} state={state} />;
      break;
    case "main":
    case "demo":
      screen = state.conn === "removed" ? <Removed app={app} state={state} /> : <Main app={app} state={state} />;
      break;
  }
  return (
    <View style={s.fill}>
      <StatusBar barStyle="light-content" />
      {screen}
    </View>
  );
}

const s = StyleSheet.create({
  fill: { flex: 1, backgroundColor: color.boot },
});
