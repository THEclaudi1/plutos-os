# Plutos mobile app (steps 1–3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A plain React Native app in `mobile/` that pairs with a Plutos computer by QR, sends tasks, shows steps and the screen picture, and answers questions with signatures from a hardware-held approval key. It has a demo mode, and runs on the iOS and Android simulators. The desktop link service speaks link protocol version 2 to match.

**Architecture:**
- The link and Noise code from branch `phone-pwa` moves into `mobile/src/` almost unchanged. So does the app's state machine.
- The screens are rebuilt in React Native.
- Storage moves to the Keychain and Keystore.
- A small native module of our own (Swift and Kotlin) holds the P-256 approval key behind per-use biometrics.
- `pikko-link` (Rust) stores each phone's approval public key and verifies a signature on every `approve` and `decline`.

**Tech Stack:**
- React Native (latest stable from the CLI template, New Architecture), TypeScript and Jest.
- `@testing-library/react-native`.
- `react-native-keychain`, `react-native-vision-camera`, `react-native-get-random-values`, `react-native-device-info`.
- `@react-navigation/bottom-tabs`.
- `@noble/{ciphers,curves,hashes}` 2.5.0, the same as #56.
- Maestro for emulator flows.
- Rust `p256` (ecdsa feature) in `pikko-link`.

**Spec:** `docs/superpowers/specs/2026-12-15-plutos-mobile-app-design.md`. Also read `docs/design/2026-12-13-phone-control.md` (sections 4, 6, 7) and `docs/design/2026-12-13-phone-control-link-protocol.md`.

**Source of reused code:** `git show origin/phone-pwa:phone/<path>`. List the files with `git ls-tree -r --name-only origin/phone-pwa phone/`.

## Global Constraints

- **The project:**
  - plain React Native CLI, no Expo;
  - `ios/` and `android/` are committed;
  - app name "Plutos";
  - iOS bundle id and Android application id `org.plutos.phone`;
  - iOS 16 or later, Android minSdk 26.
- **The link key** (X25519) is stored with `react-native-keychain`:
  - accessible `WHEN_UNLOCKED_THIS_DEVICE_ONLY`;
  - Android storage `AES_GCM_NO_AUTH`;
  - no biometric prompt on it;
  - never in backups (iOS: `ThisDeviceOnly`; Android: `android:allowBackup="false"`).
- **The approval key** (P-256):
  - created in the Secure Enclave on iOS, and in the Android Keystore with StrongBox where present;
  - user authentication on every use (iOS `.biometryCurrentSet` or `.userPresence` with the passcode fallback, Android `setUserAuthenticationParameters(0, AUTH_BIOMETRIC_STRONG | AUTH_DEVICE_CREDENTIAL)`);
  - the private half can never be exported.
- **Link protocol version 2:**
  - Both sides refuse version 1.
  - The phone shows "Update Plutos on your computer" when the computer is older.
  - The computer refuses an older phone with "Update the Plutos app".
- **Approval signature:**
  - ECDSA P-256 with SHA-256, DER-encoded, base64 (standard alphabet, padded).
  - It signs the UTF-8 bytes of `plutos-answer:v2:<room hex>:<question uuid>:<approve|decline>`.
  - No counter: a question id is a fresh UUID and is answered at most once, so the id is the nonce. **This is a deviation from the spec's "and a counter"; update spec section 6a in Task 10.**
- **Approval public key on the wire:** base64 of the 65-byte uncompressed SEC1 point (`04 || X || Y`).
- **Release builds** accept only `wss://` relays. Debug builds also accept `ws://127.0.0.1` and `ws://localhost`.
- **Words:** reuse #56's strings where a screen exists there. New strings follow the same tone: plain words, sentence case, no jargon. Exact new strings:
  - Demo banner: "Demo: not connected to a computer"
  - Removed screen: "This phone was removed from your computer" and "Pair again"
  - Pairing: "Scan the code on your computer" and "Try the demo"
  - Older computer: "Update Plutos on your computer"
  - Camera denied: "Plutos needs the camera to scan the code. Allow it in Settings."
- **Repo rules:**
  - No AI vendor names in tracked files or commits.
  - Run `core/docker/no-attribution.sh "origin/main..HEAD"` before every push.
  - Heavy CI jobs skip draft PRs, like the existing jobs in `ci.yml`.
- **Builds on the Mac:** use `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0`, and delete `target/`, `node_modules/` and `ios/Pods` in your worktree when done. The disk fills.

## Review Focus

1. **A paired phone whose approval key was invalidated** (fingerprints changed on iOS with `.biometryCurrentSet`, or the screen lock was removed on Android). Approve must fail with "Your phone's security settings changed. Pair this phone again." It must not loop or crash. Test in Task 9 (wrapper maps the native error) and Task 11 (the app shows it).
2. **The person cancels the fingerprint prompt.** The question stays open and unanswered, and the busy state clears, with no error text. Test in Task 11.
3. **An answer signed for a different question or room, or an answer with no `sig`.** `pikko-linkd` refuses it, and agentd never sees it. Test in Task 10.
4. **The app is opened with no pairing record after a restore to a new phone** (the Keychain item is gone because it was `ThisDeviceOnly`). The app shows Pairing, not a crash or a blank screen. Test in Task 4.
5. **A QR with a `ws://` non-local relay in a release build.** It is refused as unreadable. Test in Task 2, with the release flag injected.

---

### Task 1: The React Native project and its CI

**Files:**
- Create: `mobile/` from `npx @react-native-community/cli@latest init Plutos --directory mobile --package-name org.plutos.phone --skip-git-init`, then:
  - `mobile/package.json`: name `plutos-mobile`;
  - scripts `typecheck` (`tsc --noEmit`), `test` (`jest`), `lint` (`eslint .`), `test:interop` (Task 3);
- Modify: the iOS deployment target to 16.0 (Podfile `platform :ios, '16.0'` and the Xcode project).
- Modify: `android/build.gradle` `minSdkVersion = 26`.
- Modify: `android/app/src/main/AndroidManifest.xml`: `android:allowBackup="false"`.
- Modify: display name "Plutos" in `app.json`, `Info.plist` and `strings.xml`.
- Create: `mobile/README.md`: what it is, the commands, and a pointer to the spec.
- Modify: `.github/workflows/ci.yml`, three new jobs, each skipping drafts like the others:
  - `mobile` (ubuntu): `npm ci`, typecheck, lint, test;
  - `mobile-android` (ubuntu): `./gradlew assembleDebug`;
  - `mobile-ios` (macos-15): `pod install`, `xcodebuild -scheme Plutos -sdk iphonesimulator -configuration Debug build`.
  - Path filters: `mobile/**` and the workflow.
- Modify: `.gitignore` for `mobile/ios/Pods`, `mobile/android/.gradle`, `mobile/android/app/build`, `mobile/node_modules`.
- Test: `mobile/__tests__/App.test.tsx`.

**Interfaces:**
- Produces: `mobile/src/App.tsx` exporting `default function App(): JSX.Element`. It is replaced in Task 7, but the test name stays.

- [ ] **Step 1:** Generate the project as above. Remove the template's sample content from `App.tsx`; render a `Text` "Plutos".
- [ ] **Step 2: Write the test.** `App.test.tsx`: render `<App />` with `@testing-library/react-native`, and `expect(screen.getByText("Plutos")).toBeOnTheScreen()`.
- [ ] **Step 3: Run.** `cd mobile && npm run typecheck && npm test && npm run lint`. Expected: all pass.
- [ ] **Step 4: Run the Android build.** `cd mobile/android && ./gradlew assembleDebug`. Expected: BUILD SUCCESSFUL. On the Mac, `cd mobile/ios && pod install && xcodebuild -workspace Plutos.xcworkspace -scheme Plutos -sdk iphonesimulator -configuration Debug build`. Expected: BUILD SUCCEEDED.
- [ ] **Step 5: Commit.** "Mobile: React Native project, CI jobs".

### Task 2: The link and Noise code moved over

**Files:**
- Create, copied from `origin/phone-pwa`:
  - `mobile/src/noise/noise.ts`;
  - `mobile/src/link/{bytes,frame,protocol,room,qrlink,channel,client,pairing}.ts`.
- Create: `mobile/index.js`. Its first line is `import "react-native-get-random-values";`.
- Modify: `mobile/src/link/qrlink.ts`:
  - `relayUrl(u: string, opts?: { allowLocalWs?: boolean }): string | null` accepts `wss://` always, and `ws://127.0.0.1` / `ws://localhost` (any port) only when `allowLocalWs`.
  - `parseQr(text: string, opts?: { allowLocalWs?: boolean })` takes the **whole scanned text** (a URL) and finds the `#` fragment itself. It still accepts a bare fragment.
- Create: `mobile/src/config.ts`: `export const ALLOW_LOCAL_WS: boolean = __DEV__;`.
- Test: `mobile/__tests__/link/*.test.ts`, ported from `origin/phone-pwa:phone/tests/unit/` (the framing, QR link, Noise and protocol tests): `vitest` imports become Jest globals, with the same assertions.

**Interfaces:**
- Produces (unchanged from #56 unless stated):
  - `LinkClient(cfg: ClientConfig, ev: ClientEvents)` with `start()`, `stop()`, `nudge()`, and `request(req: Request): Promise<Answer>`;
  - `pair(qr, phoneName, key: StaticKey, hooks, opts): Promise<Paired>`;
  - `parseQr`;
  - `rawStaticKey(secret: Uint8Array): StaticKey`, `randomSecret()`;
  - the types `Request`, `Res`, `Ev`, `Hello`, `Paired`, `QrLink` and `ConnState`.

- [ ] **Step 1:** Copy the files and port the unit tests.
- [ ] **Step 2: Add the failing tests to `qrlink.test.ts`:**
  - `parseQr("https://plutos.example/pair#<valid fragment>")` returns `ok: true`, the same as the bare fragment;
  - a fragment whose `u=` is `ws://relay.example` gives `{ ok: false, error: "unreadable" }`, with or without `allowLocalWs`;
  - `u=ws://127.0.0.1:9000` is `ok` only with `{ allowLocalWs: true }`, and `"unreadable"` without it.
- [ ] **Step 3: Run.** `npm test -- link`. The new tests fail, and the ported ones pass.
- [ ] **Step 4: Implement** the two `qrlink.ts` changes.
- [ ] **Step 5: Run.** `npm test`. Expected: all pass.
- [ ] **Step 6: Commit.** "Mobile: link and Noise code from the phone web app".

### Task 3: Interop tests against the real `pikko-linkd` and relay

**Files:**
- Create, copied from `origin/phone-pwa:phone/tests/interop/`:
  - `mobile/tests/interop/{rig.ts,fake-agentd.ts,interop.test.ts}`;
  - paths adjusted (`phoneDir` → the `mobile` folder; `core` is `../core`).
- Create: `mobile/jest.interop.config.js`: node environment, `testMatch: ["<rootDir>/tests/interop/**/*.test.ts"]`, a 120 s timeout.
- Create: `mobile/tests/interop/node-ws.ts`, giving `WebSocket` from the `ws` package (dev dependency) to `LinkClient` and `pair` through their `WS` option.
- Modify: `ci.yml` job `mobile-interop` (ubuntu, Rust toolchain 1.93.1, skips drafts): `npm ci`, `npm run test:interop`.

**Interfaces:**
- Consumes: Task 2's `pair` and `LinkClient`.
- Produces: `Rig.start(): Promise<Rig>` with `relayUrl`, `qrFragment(): Promise<string>`, `allow(code)`, `remove(phoneId)` and `stop()`. Keep whatever names `rig.ts` already has.

- [ ] **Step 1:** Copy and adjust. Keep every #56 interop case: pairing with Allow, a refused pairing, task and steps, question and answer, snapshot, and removal.
- [ ] **Step 2: Run.** `cd mobile && npm run test:interop`. Expected: all pass against protocol 1. These tests are updated to version 2 in Task 11.
- [ ] **Step 3: Commit.** "Mobile: interop tests against pikko-linkd and plutos-relay".

### Task 4: Pairing storage on the Keychain and Keystore

**Files:**
- Create: `mobile/src/link/keystore.ts`, replacing #56's browser version.
- Test: `mobile/__tests__/link/keystore.test.ts`, with `jest.mock("react-native-keychain")` over an in-memory map.

**Interfaces:**
- Produces:
  ```ts
  export type Level = "view_only" | "view_and_approve";
  export interface PairingRecord {
    version: 2;
    linkKey: string;          // base64 of the 32-byte X25519 private key
    approvalKey: string;      // base64 of the 65-byte public point (Task 9 makes it)
    computerKey: string;      // base64, 32 bytes
    room: string;             // hex
    relay: string;
    computerName: string;
    level: Level;
    pairedAt: number;
  }
  export async function loadPairing(): Promise<PairingRecord | null>;
  export async function savePairing(rec: PairingRecord): Promise<void>;
  export async function forgetPairing(): Promise<void>;
  export function staticKeyOf(rec: Pick<PairingRecord, "linkKey">): StaticKey;
  ```
- The Keychain service is `org.plutos.phone.pairing`, holding one JSON item with the options from Global Constraints.

- [ ] **Step 1: Write the failing tests:**
  - save, then load, returns an equal record;
  - `forgetPairing` makes load return `null`;
  - load with no item returns `null` (Review Focus 4);
  - load with an item whose JSON is broken, or whose `version !== 2`, returns `null` and removes the item;
  - `setGenericPassword` was called with `accessible: WHEN_UNLOCKED_THIS_DEVICE_ONLY` and `storage: AES_GCM_NO_AUTH`.
- [ ] **Step 2: Run.** `npm test -- keystore`. Expected: FAIL (module missing).
- [ ] **Step 3: Implement** `keystore.ts`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit.** "Mobile: pairing stored in the Keychain and Keystore".

### Task 5: The app's state, ported

**Files:**
- Create: `mobile/src/state/app.ts`, from `origin/phone-pwa:phone/src/state/app.ts`.
- Test: `mobile/__tests__/state/app.test.ts`, ported from `phone/tests/unit/app.test.ts`.

**Interfaces:**
- Consumes: Task 2 (`LinkClient`, `pair`, `parseQr`), Task 4 (storage).
- Produces: the `App` class and its public API from #56: `init`, `setPhoneName`, `startPairing`, `cancelPairing`, `retryPairing`, `dismissPairFailure`, `forget`, `setTab`, `sendTask(text, mode)`, `stopTask`, `answer(id, yes)`, `refreshScreen(quiet?)`, `subscribe(listener)`, `state: AppState`. The `AppState`, `Boot`, `Task`, `Question` and `Shot` types are unchanged, with these changes:
  - `Deps` loses `hash`, `clearHash`, `userAgent` and `push`.
  - `Deps` gains:
    - `deviceName: () => Promise<string>`;
    - `connection?: (cfg: ClientConfig, ev: ClientEvents) => Connection`, so demo mode can stand in;
    - `approvalKey: ApprovalKey`. Create `mobile/src/native/approvalKey.ts` here with only the `ApprovalKey` and `ApprovalError` types (exactly as in Task 9's Interfaces); Task 9 adds the implementation. Tests use a fake.
  - `useScannedLink(text: string)` replaces `usePastedLink`. It takes the whole scanned text and goes to `invite`, or to `welcome` with `problem`.
  - `Boot` gains `{ name: "demo" }`.
  - `AppState` gains `demo: boolean`.
- Add `export interface Connection { start(): void; stop(): void; nudge(): void; request(req: Request): Promise<Answer>; state: ConnState }`, which `LinkClient` already satisfies.
- Add `export function rnDeps(): Deps`, wiring the real modules. `deviceName` uses `react-native-device-info`'s `getDeviceName()`.

- [ ] **Step 1:** Port the code and tests, dropping the browser-only cases (hash link, user-agent name, web push). Every other #56 case stays.
- [ ] **Step 2: Add failing tests:**
  - `useScannedLink("https://x/pair#<valid>")` moves `boot` to `invite`;
  - `useScannedLink("hello")` moves it to `welcome` with `problem: "unreadable"`;
  - `init()` with no stored record ends in `welcome`.
- [ ] **Step 3: Run.** `npm test -- state`. Expected: the new tests fail.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run.** Expected: PASS.
- [ ] **Step 6: Commit.** "Mobile: the app's state and actions".

### Task 6: The demo computer

**Files:**
- Create: `mobile/src/demo/computer.ts`.
- Create: `mobile/src/demo/screen.png`, a sample screen picture (720 px wide, made from a desktop golden such as `desktop/ui/tests/goldens/` home, no personal content).
- Modify: `mobile/src/state/app.ts`:
  - `startDemo()` sets `demo: true`, `boot: main`, `computerName: "Demo computer"`, and uses `DemoComputer` as the connection;
  - `leaveDemo()` returns to `welcome` and stores nothing.
- Test: `mobile/__tests__/demo/computer.test.ts`, and demo cases in `app.test.ts`.

**Interfaces:**
- Produces: `export class DemoComputer implements Connection`. Its `constructor(ev: ClientEvents, timing?: { stepMs?: number })` defaults to 1200 ms.
  - Behaviour on `request`:
    - `do` and `ask`: emits `progress` events for three steps, "Opening Files", "Finding last week's notes" and "Making your timetable", then a `question` event with summary "Delete 5 files?", details `["5 old drafts in Documents"]`, approve label "Delete" and where `"device"`.
    - `approve`: finishes the task. `decline`: stops it.
    - `snapshot`: returns the bundled picture.
    - `pending`: returns the open question, if any.
  - It never opens a socket.

- [ ] **Step 1: Write the failing tests** (Jest fake timers):
  - after `request({type:"do", goal:"make my timetable"})` and advancing 3 × 1200 ms, the events are three `progress` events in order, then one `question` with the exact strings above;
  - `approve` with that id answers `ok` and emits `question_closed`;
  - `snapshot` answers with an image;
  - `App.startDemo()` sets `demo: true` and `boot.name === "main"`;
  - `leaveDemo()` leaves `loadPairing()` still `null`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit.** "Mobile: demo computer".

### Task 7: The screens

**Files:**
- Create:
  - `mobile/src/ui/Root.tsx`: switches on `boot`;
  - `mobile/src/ui/Welcome.tsx`: "Scan the code on your computer", "Try the demo", and the problem text from #56;
  - `mobile/src/ui/Pairing.tsx`: invite, code and pair-failed states, with #56's words;
  - `mobile/src/ui/Main.tsx`: bottom tabs Tasks, Questions (with a count badge) and Screen;
  - `mobile/src/ui/Tasks.tsx`, `mobile/src/ui/Questions.tsx`, `mobile/src/ui/ScreenTab.tsx`;
  - `mobile/src/ui/Removed.tsx`: "This phone was removed from your computer" and "Pair again";
  - `mobile/src/ui/DemoBanner.tsx`: "Demo: not connected to a computer" and "Leave demo";
  - `mobile/src/ui/theme.ts`: the Heart tokens, copied from `desktop/ui/src/lib/` tokens;
  - `mobile/src/ui/useApp.ts`: subscribes to `App`;
  - fonts Inter and Unbounded, from the same `@fontsource-variable` files #56 used, linked via `react-native.config.js` assets.
- Modify: `mobile/src/App.tsx`: creates `App(rnDeps())`, calls `init()` and renders `Root`.
- Test: `mobile/__tests__/ui/*.test.tsx`, one file per screen, on a hand-made `AppState`, the same states as #56's `tests/screens/test-page.tsx`.

**Interfaces:**
- Consumes: Task 5's `App`, `AppState`, `Boot` and `Question`, and Task 6's `startDemo` and `leaveDemo`.
- Produces: `Root({ app }: { app: App })`. Each screen takes `{ app: App; state: AppState }`.

- [ ] **Step 1: Write the failing tests, one per state:**
  - Welcome shows both buttons, and "Try the demo" calls `app.startDemo`.
  - Pairing at `stage: "code"` shows "4821" and the computer's name.
  - Tasks:
    - typing and Send calls `sendTask(text, "do")`;
    - steps render as text, with done ones marked through their accessibility state;
    - Stop calls `stopTask`.
  - Questions shows the summary, the details, the "where" label and the two buttons. Approve calls `answer(id, true)`. While `busy`, both buttons are disabled.
  - Screen shows the picture with an accessibility label, and Refresh calls `refreshScreen()`.
  - Removed shows its two strings.
  - The demo banner shows on Main when `demo` is true.
  - Every button has an `accessibilityLabel` (one test walks the tree).
- [ ] **Step 2: Run.** `npm test -- ui`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS. Then run the app on the iOS simulator and the Android emulator (`npx react-native run-ios`, `run-android`), and click through demo mode by hand. Note anything broken.
- [ ] **Step 5: Commit.** "Mobile: screens and demo mode".

### Task 8: QR scanner

**Files:**
- Create: `mobile/src/ui/Scanner.tsx`. It uses `react-native-vision-camera`'s `useCodeScanner({ codeTypes: ["qr"] })`, and calls `app.useScannedLink(value)` on the first code, then stops.
- Modify: `Welcome.tsx`: "Scan the code on your computer" opens the scanner. In debug builds only, a "Paste a link" field calls `useScannedLink`; emulator flows need it.
- Modify: `Info.plist` `NSCameraUsageDescription` "Plutos uses the camera to scan the pairing code on your computer." Add the camera permission to `AndroidManifest.xml`.
- Test: `mobile/__tests__/ui/Scanner.test.tsx`, with vision-camera mocked.

**Interfaces:**
- Consumes: Task 5's `useScannedLink`.
- Produces: `Scanner({ app, onClose }: { app: App; onClose(): void })`.

- [ ] **Step 1: Write the failing tests:**
  - with permission denied, it shows "Plutos needs the camera to scan the code. Allow it in Settings." and a button that calls `Linking.openSettings`;
  - a mocked scan of `"https://x/pair#<valid>"` calls `useScannedLink` once, even if two codes arrive.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit.** "Mobile: QR scanner".

### Task 9: The approval key (native module)

**Files:**
- Create: `mobile/ios/Plutos/ApprovalKey.swift` and `ApprovalKey.m` (the bridge).
  - It uses a `SecKey` in the Secure Enclave (`kSecAttrTokenIDSecureEnclave`), tag `org.plutos.phone.approval`, with `SecAccessControlCreateWithFlags(..., kSecAttrAccessibleWhenUnlockedThisDeviceOnly, [.privateKeyUsage, .biometryCurrentSet], ...)`.
  - It falls back to `.userPresence` when the device has no biometrics.
  - It signs with `.ecdsaSignatureMessageX962SHA256`, through an `LAContext` with `localizedReason`.
- Create: `mobile/android/app/src/main/java/org/plutos/phone/ApprovalKeyModule.kt` and `ApprovalKeyPackage.kt`.
  - It uses `KeyPairGenerator` EC `secp256r1` in `AndroidKeyStore`, alias `org.plutos.phone.approval`, purpose SIGN, digest SHA256.
  - `setUserAuthenticationRequired(true)`, `setUserAuthenticationParameters(0, AUTH_BIOMETRIC_STRONG or AUTH_DEVICE_CREDENTIAL)`, and `setIsStrongBoxBacked(true)` with a retry without it on `StrongBoxUnavailableException`.
  - It signs `SHA256withECDSA` through a `BiometricPrompt` with a `CryptoObject(signature)`.
  - It returns the public key as the raw 65-byte point taken from the X.509 encoding.
- Create: `mobile/src/native/approvalKey.ts`.
- Test: `mobile/__tests__/native/approvalKey.test.ts`, with `NativeModules.ApprovalKey` mocked.

**Interfaces:**
- Produces:
  ```ts
  export type ApprovalError = "cancelled" | "invalidated" | "unavailable";
  export interface ApprovalKey {
    create(): Promise<string>;                       // base64 65-byte public point; replaces any old key
    sign(message: string, reason: string): Promise<{ ok: true; sig: string } | { ok: false; error: ApprovalError }>;
    remove(): Promise<void>;
  }
  export const approvalKey: ApprovalKey;
  export function answerMessage(room: string, id: string, yes: boolean): string; // "plutos-answer:v2:<room>:<id>:<approve|decline>"
  ```
- The native errors map as follows:
  - iOS `errSecUserCanceled`, `LAError.userCancel` and `LAError.appCancel` give `cancelled`.
  - iOS key not found, or `errSecAuthFailed` on a key whose biometry set changed, give `invalidated`.
  - Android `KeyPermanentlyInvalidatedException` and a missing alias give `invalidated`.
  - `BiometricPrompt.ERROR_USER_CANCELED`, `ERROR_NEGATIVE_BUTTON` and `ERROR_CANCELED` give `cancelled`.
  - Anything else gives `unavailable`.

- [ ] **Step 1: Write the failing tests:**
  - `answerMessage("aa11", "6f1c…", true) === "plutos-answer:v2:aa11:6f1c…:approve"`;
  - the wrapper maps the mocked native rejection codes `"E_CANCELLED"`, `"E_INVALIDATED"` and `"E_OTHER"` to `cancelled`, `invalidated` and `unavailable` (Review Focus 1).
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement** the native modules, rejecting with those three codes, and the wrapper.
- [ ] **Step 4: Run.** `npm test` passes. The Android `assembleDebug` and iOS simulator builds from Task 1 still succeed. On a real phone or an emulator with a fingerprint enrolled, a dev button (debug builds only) creates a key and signs "test", and the prompt appears. Record the result in the PR.
- [ ] **Step 5: Commit.** "Mobile: hardware approval key".

### Task 10: `pikko-link` speaks link protocol version 2

**Files:**
- Modify: `core/pikko-link/src/noise.rs:13`: `pub const PROTOCOL: u32 = 2;`.
- Modify: `core/pikko-link/src/store.rs`:
  - `Phone` gains `#[serde(default)] pub approval_key: String` (base64 65 bytes);
  - `add_phone(name, public_key, approval_key: &[u8], level)`.
- Modify: `core/pikko-link/src/link.rs`:
  - at pairing step 3 (about line 872 onward), read `v` and `approval_key` from the phone's payload;
  - if `v < 2`, or the key is missing or not a valid P-256 point, end the pairing and send the phone `{"refused": "Update the Plutos app"}` through the channel;
  - at `Vetted::Answer` (about line 577), call `approval::verify(&phone.approval_key, &phone.room, id, yes, sig)` before anything goes to agentd, and refuse with "That answer couldn't be checked. Try again." on failure.
- Modify: `core/pikko-link/src/allow.rs`:
  - `Vetted::Answer { id, yes, sig: String }`;
  - `vet` requires a `sig` string field, at most 200 characters, on `approve` and `decline`, and refuses with "That answer couldn't be checked. Try again." when it is missing.
- Create: `core/pikko-link/src/approval.rs`: `pub fn verify(public_b64: &str, room: &str, id: Uuid, yes: bool, sig_b64: &str) -> bool`, using `p256::ecdsa::{VerifyingKey, Signature}` with `Signature::from_der`. It verifies the message from Global Constraints.
- Modify: `core/pikko-link/Cargo.toml`: `p256 = { version = "0.13", features = ["ecdsa"] }`. Update `core/Cargo.lock`.
- Modify: `core/pikko-link/src/phone.rs`: `FakePhone` makes a P-256 key with `p256::ecdsa::SigningKey::random` and signs its answers, so existing tests keep working.
- Modify: `docs/design/2026-12-13-phone-control-link-protocol.md`, sections 3 and 5: version 2, `approval_key` in pairing message 3, `sig` on answers, and the signed message.
- Modify: spec section 6a: replace "and a counter" with the nonce reasoning from Global Constraints.
- Test:
  - `core/pikko-link/src/approval.rs` (unit);
  - `core/pikko-link/tests/protocol.rs` and `tests/link.rs` (additions).

**Interfaces:**
- Produces, for Task 11:
  - pairing message 3's payload is `{"v": 2, "name": "<name>", "approval_key": "<base64 65 bytes>"}`;
  - answers are `{"type": "approve" | "decline", "id": "<uuid>", "sig": "<base64 DER>"}`.

- [ ] **Step 1: Write the failing tests:**
  - `approval.rs`: a signature from a fresh `SigningKey` over the right message verifies; the same signature with `yes` flipped, a different id, a different room, a different key, or garbage base64 does not.
  - `tests/link.rs`: a phone pairing with `v: 1` is refused, with "Update the Plutos app", and nothing is stored.
  - Another: a paired `FakePhone` answering with a valid signature reaches the fake agentd as `Approve`.
  - Another: answering with a signature for another question id, or with no `sig`, is refused, and the fake agentd receives nothing (Review Focus 3).
  - `allow.rs`: `vet` on `{"type":"approve","id":<uuid>}` without `sig` refuses.
- [ ] **Step 2: Run.** `cd core && CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo test -p pikko-link`. Expected: the new tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** `cargo test -p pikko-link && cargo clippy -p pikko-link --all-targets -- -D warnings && cargo fmt --check`. Expected: PASS. Also `cd desktop && cargo test -p pikko-shell-core phonelink`, since the desktop reads the store. Expected: PASS.
- [ ] **Step 5: Commit.** "Phone link: protocol 2, approvals signed by the phone's hardware key".

### Task 11: The app pairs and answers with protocol 2

**Files:**
- Modify: `mobile/src/link/pairing.ts`:
  - `PROTOCOL = 2`;
  - message 3's payload adds `approval_key`;
  - `pair(qr, phoneName, key, approvalPublic: string, hooks, opts)`;
  - a computer `hello` with `v < 2` throws `LinkError("older", "Update Plutos on your computer")`.
- Modify: `mobile/src/link/protocol.ts`: `approve` and `decline` requests carry `sig: string`.
- Modify: `mobile/src/state/app.ts`:
  - `startPairing` calls `deps.approvalKey.create()` first, and stores its result in `PairingRecord.approvalKey`;
  - `answer(id, yes)` calls `deps.approvalKey.sign(answerMessage(room, id, yes), reason)`, where `reason` is the question's summary.
    - On `cancelled`, it clears `busy` and sends nothing, with no error (Review Focus 2).
    - On `invalidated`, the error is "Your phone's security settings changed. Pair this phone again." (Review Focus 1).
    - On `unavailable`, the error is "Your phone couldn't confirm it's you. Try again."
  - `forget()` also calls `approvalKey.remove()`.
- Modify: `mobile/tests/interop/*`: the rig phone uses a software P-256 key (`@noble/curves` p256, DER output) behind the `ApprovalKey` interface.
- Test: `app.test.ts` additions and the interop additions.

**Interfaces:**
- Consumes:
  - Task 9's `ApprovalKey` and `answerMessage`;
  - Task 10's wire formats;
  - Task 4's `PairingRecord.approvalKey`.

- [ ] **Step 1: Write the failing tests:**
  - `app.test.ts`:
    - with a fake key, `answer(id, true)` sends `{type:"approve", id, sig}` where `sig` is the fake's output for `answerMessage(room, id, true)`;
    - a fake returning `cancelled` sends nothing and leaves the question with no `busy` and no `error`;
    - `invalidated` sets the exact error string above.
  - Pairing against a fake computer `hello` of `v: 1` ends in `pair-failed` with "Update Plutos on your computer".
  - Interop:
    - full pairing at protocol 2, then an approve from the rig phone, reaches the fake agentd;
    - an approve whose signature covers a different id is refused.
- [ ] **Step 2: Run.** `npm test && npm run test:interop`. Expected: the new tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: all pass.
- [ ] **Step 5: Commit.** "Mobile: protocol 2 pairing and signed answers".

### Task 12: Emulator flows in CI

**Files:**
- Create: `mobile/e2e/demo.yaml` (Maestro):
  - launch;
  - tap "Try the demo";
  - see "Demo: not connected to a computer";
  - type "make my timetable" and send;
  - wait for "Delete 5 files?";
  - open Questions and tap Decline;
  - see the question gone;
  - open Screen and see the picture;
  - tap "Leave demo";
  - see "Scan the code on your computer".
- Create: `mobile/e2e/paired.yaml`:
  - paste the rig's link (debug "Paste a link");
  - the test harness taps Allow through the rig's control socket;
  - send a task;
  - see a step.

  The approve path needs a biometric, so the flow ends at the question showing. The signed approve is covered by Task 11's interop test.
- Create: `mobile/e2e/run-paired.sh`: starts the Task 3 rig in the background, prints the link for Maestro (`maestro test -e LINK=...`), and allows the pairing code when the rig reports it.
- Modify: `ci.yml` job `mobile-e2e-android` (ubuntu, `reactivecircus/android-emulator-runner`, API 34, skips drafts): build debug, install it, run both flows.

**Interfaces:**
- Consumes:
  - Task 3's `Rig`;
  - Task 8's debug "Paste a link";
  - Task 7's visible strings.

- [ ] **Step 1:** Write `demo.yaml`. Run `maestro test mobile/e2e/demo.yaml` on a local emulator. Expected: PASS.
- [ ] **Step 2:** Write `paired.yaml` and `run-paired.sh`. Run `mobile/e2e/run-paired.sh`. Expected: PASS.
- [ ] **Step 3:** Add the CI job. Push, and confirm the job passes in the PR.
- [ ] **Step 4: Commit.** "Mobile: emulator flows in CI".

---

## After this plan

Steps 4 and 5 of the spec need things only the founder can provide, so they get their own plan once these are ready:
- **Notifications:** the deployed relay and domain, the APNs key and the Firebase project.
- **Store release:** the US$25 Play account, the signing secrets and the privacy page.
