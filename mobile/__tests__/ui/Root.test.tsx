import React from "react";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { Root } from "../../src/ui/Root";
import { fake, states } from "../../tests/ui/fixtures";

test("follows the app through its boot states", async () => {
  const f = fake({ boot: { name: "loading" } });
  await render(<Root app={f.app} />);
  expect(screen.getByLabelText("Loading")).toBeOnTheScreen();
  const seen: [string, string][] = [
    ["welcome", "Scan the code on your computer"],
    ["invite", "Pair with this computer?"],
    ["pairing-connecting", "Reaching your computer"],
    ["pairing-code", "Does Dell XPS show this code?"],
    ["pair-failed", "Pairing didn't work"],
    ["tasks-empty", "What should Plutos do?"],
    ["removed", "This phone was removed from your computer"],
  ];
  for (const [name, text] of seen) {
    await act(async () => f.set({ boot: { name: "main" }, conn: "live", ...states[name] }));
    expect(screen.getByText(text)).toBeOnTheScreen();
  }
});

test("the demo boot state shows Main with the banner", async () => {
  const f = fake({ boot: { name: "demo" }, demo: true });
  await render(<Root app={f.app} />);
  expect(screen.getByText("Demo: not connected to a computer")).toBeOnTheScreen();
});

test("Scan the code on your computer opens the scanner, Cancel returns", async () => {
  const f = fake(states.welcome);
  await render(<Root app={f.app} />);
  await fireEvent.press(screen.getByRole("button", { name: "Scan the code on your computer" }));
  expect(screen.getByText("Point the camera at the code on your computer.")).toBeOnTheScreen();
  await fireEvent.press(screen.getByRole("button", { name: "Cancel" }));
  expect(screen.queryByText("Point the camera at the code on your computer.")).toBeNull();
});
