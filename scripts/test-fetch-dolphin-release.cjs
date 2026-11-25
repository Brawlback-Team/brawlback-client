const assert = require("node:assert/strict");
const { test } = require("node:test");
const {
  DEFAULT_RELEASE_TAG,
  DEFAULT_REPOSITORY,
  assetName,
  releaseSource,
  releaseUrl,
} = require("./fetch-dolphin-release.cjs");

test("client builds consume the stable Dolphin channel", () => {
  assert.equal(DEFAULT_REPOSITORY, "Brawlback-Team/Brawlback-Dolphin");
  assert.equal(DEFAULT_RELEASE_TAG, "stable");
  assert.equal(assetName("windows"), "Brawlback-Dolphin-Windows-x86_64.zip");
  assert.equal(assetName("linux"), "Brawlback-Dolphin-Linux-x86_64.zip");
  assert.equal(assetName("macos"), "Brawlback-Dolphin-macOS-x86_64.zip");
  assert.equal(
    releaseUrl("windows"),
    "https://github.com/Brawlback-Team/Brawlback-Dolphin/releases/download/stable/Brawlback-Dolphin-Windows-x86_64.zip",
  );
  assert.throws(() => assetName("freebsd"));
});

test("forks may select another public Dolphin repository and release tag", () => {
  assert.deepEqual(
    releaseSource({ repository: "Contributor/Brawlback-Dolphin", tag: "testing" }),
    { repository: "Contributor/Brawlback-Dolphin", tag: "testing" },
  );
  assert.equal(
    releaseUrl("linux", { repository: "Contributor/Brawlback-Dolphin", tag: "testing" }),
    "https://github.com/Contributor/Brawlback-Dolphin/releases/download/testing/Brawlback-Dolphin-Linux-x86_64.zip",
  );
  assert.throws(() => releaseSource({ repository: "https://example.com/repo", tag: "stable" }));
  assert.throws(() => releaseSource({ repository: "Contributor/repo", tag: "../latest" }));
});
