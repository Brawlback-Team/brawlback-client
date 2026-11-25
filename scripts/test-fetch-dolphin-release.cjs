const assert = require("node:assert/strict");
const { test } = require("node:test");
const {
  REPOSITORY,
  RELEASE_TAG,
  assetName,
  releaseUrl,
} = require("./fetch-dolphin-release.cjs");

test("client builds consume the stable Dolphin channel", () => {
  assert.equal(REPOSITORY, "Brawlback-Team/Brawlback-Dolphin");
  assert.equal(RELEASE_TAG, "stable");
  assert.equal(assetName("windows"), "Brawlback-Dolphin-Windows-x86_64.zip");
  assert.equal(assetName("linux"), "Brawlback-Dolphin-Linux-x86_64.zip");
  assert.equal(assetName("macos"), "Brawlback-Dolphin-macOS-x86_64.zip");
  assert.equal(
    releaseUrl("windows"),
    "https://github.com/Brawlback-Team/Brawlback-Dolphin/releases/download/stable/Brawlback-Dolphin-Windows-x86_64.zip",
  );
  assert.throws(() => assetName("freebsd"));
});
