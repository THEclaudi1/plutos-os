module.exports = {
  preset: '@react-native/jest-preset',
  // The @noble packages ship as ES modules; let Babel compile them.
  transformIgnorePatterns: [
    'node_modules/(?!((jest-)?react-native|@react-native(-community)?|@noble)/)',
  ],
};
