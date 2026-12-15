/* eslint-env jest */
// Screen tests run with no notch and with reduced motion, so nothing loops.
jest.mock('react-native-safe-area-context', () => require('react-native-safe-area-context/jest/mock').default);

const { AccessibilityInfo } = require('react-native');
jest.spyOn(AccessibilityInfo, 'isReduceMotionEnabled').mockResolvedValue(true);
