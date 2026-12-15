# Plutos phone app

The phone app for Plutos OS: a plain React Native app (no Expo), with `ios/` and
`android/` committed. App name "Plutos"; bundle id and application id `org.plutos.phone`;
iOS 16+, Android 8.0+ (minSdk 26).

The design is the phone control spec, `docs/design/2026-12-13-phone-control.md`.

## Commands

Run from this folder (`mobile/`):

- `npm ci`: install
- `npm run typecheck`: `tsc --noEmit`
- `npm run lint`: `eslint .`
- `npm test`: Jest
- `npm start`: Metro
- `npm run android` / `npm run ios`: build and run on an emulator or simulator
  (iOS needs `cd ios && pod install` first)
