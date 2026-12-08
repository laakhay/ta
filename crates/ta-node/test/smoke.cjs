const assert = require("node:assert/strict");
const { copyFileSync, existsSync } = require("node:fs");
const path = require("node:path");

const targetDir = path.resolve(__dirname, "../../../target/debug");
const libraryNames = ["libta_node.so", "libta_node.dylib", "ta_node.dll"];
const libraryPath = libraryNames
  .map((name) => path.join(targetDir, name))
  .find(existsSync);
assert.ok(libraryPath, `ta-node library not found under ${targetDir}`);

const addonPath = path.join(targetDir, "ta_node.node");
copyFileSync(libraryPath, addonPath);
const ta = require(addonPath);
const fixturePath = path.join(__dirname, "fixtures/parity_cases.json");
const fixture = require(fixturePath);
const { series, high, low, close, volume, periods } = fixture;
const length = series.length;

assert.equal(typeof ta.engineVersion(), "string");
assert.equal(ta.sma(series, periods.short).length, length);
assert.equal(ta.rsi(series, periods.short).length, length);
assert.equal(ta.atr(high, low, close, periods.short).length, length);
assert.equal(ta.obv(close, volume).length, length);

const macd = ta.macd(series, periods.fast, periods.slow, periods.signal);
assert.deepEqual(Object.keys(macd).sort(), ["histogram", "macd", "signal"]);
assert.equal(macd.macd.length, length);
assert.equal(macd.signal.length, length);
assert.equal(macd.histogram.length, length);

const bands = ta.bbands(series, periods.short, 2);
assert.deepEqual(Object.keys(bands).sort(), ["lower", "middle", "upper"]);
assert.equal(bands.upper.length, length);
assert.equal(bands.middle.length, length);
assert.equal(bands.lower.length, length);

const adx = ta.adx(high, low, close, periods.short);
assert.deepEqual(Object.keys(adx).sort(), ["adx", "minusDi", "plusDi"]);
assert.equal(adx.adx.length, length);
assert.equal(adx.plusDi.length, length);
assert.equal(adx.minusDi.length, length);

console.log("ta-node runtime smoke passed");
