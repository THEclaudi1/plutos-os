import React from "react";
import { Linking } from "react-native";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { Scanner } from "../../src/ui/Scanner";
import { fake } from "../../tests/ui/fixtures";

// The camera is native; stand in for the pieces the scanner uses.
const mockCam = {
  permission: { hasPermission: true, canRequestPermission: false, requestPermission: jest.fn(async () => true) },
  onScanned: undefined as undefined | ((o: { value?: string }[]) => void),
};
jest.mock("react-native-vision-camera", () => {
  const { View } = require("react-native");
  return {
    Camera: (p: object) => <View testID="camera" {...p} />,
    useCameraDevice: () => ({ id: "back" }),
    useCameraPermission: () => mockCam.permission,
    useObjectOutput: (o: { onObjectsScanned: (x: { value?: string }[]) => void }) => {
      mockCam.onScanned = o.onObjectsScanned;
      return {};
    },
    isScannedCode: (o: object) => "value" in o,
  };
});

beforeEach(() => {
  mockCam.permission = { hasPermission: true, canRequestPermission: false, requestPermission: jest.fn(async () => true) };
});

test("with the camera denied it says so and opens Settings", async () => {
  mockCam.permission = { hasPermission: false, canRequestPermission: false, requestPermission: jest.fn(async () => false) };
  const open = jest.spyOn(Linking, "openSettings").mockResolvedValue();
  const f = fake();
  await render(<Scanner app={f.app} onClose={() => {}} />);
  expect(screen.getByText("Plutos needs the camera to scan the code. Allow it in Settings.")).toBeOnTheScreen();
  await fireEvent.press(screen.getByRole("button", { name: "Open Settings" }));
  expect(open).toHaveBeenCalledTimes(1);
});

test("asks for the camera when it has not been asked yet", async () => {
  mockCam.permission = { hasPermission: false, canRequestPermission: true, requestPermission: jest.fn(async () => true) };
  const f = fake();
  await render(<Scanner app={f.app} onClose={() => {}} />);
  expect(mockCam.permission.requestPermission).toHaveBeenCalledTimes(1);
});

test("a scanned link is used once, even if two codes arrive", async () => {
  const f = fake();
  const onClose = jest.fn();
  await render(<Scanner app={f.app} onClose={onClose} />);
  const link = "https://x/pair#abc";
  await act(async () => {
    mockCam.onScanned?.([{ value: link }, { value: link }]);
    mockCam.onScanned?.([{ value: link }]);
  });
  expect(f.calls.useScannedLink).toHaveBeenCalledTimes(1);
  expect(f.calls.useScannedLink).toHaveBeenCalledWith(link);
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("the paste field is there in debug builds and uses the link", async () => {
  const f = fake();
  await render(<Scanner app={f.app} onClose={() => {}} />);
  await fireEvent.changeText(screen.getByLabelText("Paste a link"), "https://x/pair#abc");
  await fireEvent.press(screen.getByRole("button", { name: "Use this link" }));
  expect(f.calls.useScannedLink).toHaveBeenCalledWith("https://x/pair#abc");
});

test("Cancel closes it", async () => {
  const f = fake();
  const onClose = jest.fn();
  await render(<Scanner app={f.app} onClose={onClose} />);
  await fireEvent.press(screen.getByRole("button", { name: "Cancel" }));
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("there is no paste field in a release build", async () => {
  const dev = (globalThis as { __DEV__?: boolean }).__DEV__;
  (globalThis as { __DEV__?: boolean }).__DEV__ = false;
  try {
    const f = fake();
    await render(<Scanner app={f.app} onClose={() => {}} />);
    expect(screen.queryByLabelText("Paste a link")).toBeNull();
  } finally {
    (globalThis as { __DEV__?: boolean }).__DEV__ = dev;
  }
});
