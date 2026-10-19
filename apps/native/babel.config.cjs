// Varlock's plugin replaces each static `ENV.KEY` with its value.
const varlock = require("@varlock/expo-integration/babel-plugin")

module.exports = {
  plugins: [varlock],
  presets: ["babel-preset-expo"],
}
