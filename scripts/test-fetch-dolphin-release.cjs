const assert = require("node:assert/strict");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");
const { assetName, parseChecksum, readLock, sha256 } = require("./fetch-dolphin-release.cjs");

test("Dolphin release lock requires an exact repository, tag, and commit", (t) => {
  const directory = mkdtempSync(join(tmpdir(), "brawlback-dolphin-lock-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const file = join(directory, "dolphin.json");
  const valid = {
    repository: "Brawlback-Team/Brawlback-Dolphin",
    tag: "v0.1.40",
    commit: "a".repeat(40),
  };
  writeFileSync(file, JSON.stringify(valid));
  assert.deepEqual(readLock(file), valid);
  for (const mutation of [
    { repository: "not-a-repository" },
    { tag: "" },
    { tag: "latest/release" },
    { commit: "abc" },
  ]) {
    writeFileSync(file, JSON.stringify({ ...valid, ...mutation }));
    assert.throws(() => readLock(file));
  }
});

test("Dolphin assets and sidecar checksums are platform-specific and exact", () => {
  assert.equal(assetName("windows"), "Brawlback-Dolphin-Windows-x86_64.zip");
  assert.equal(assetName("linux"), "Brawlback-Dolphin-Linux-x86_64.zip");
  assert.equal(assetName("macos"), "Brawlback-Dolphin-macOS-x86_64.zip");
  assert.throws(() => assetName("freebsd"));
  const name = assetName("windows");
  const digest = sha256(Buffer.from("Dolphin"));
  assert.equal(parseChecksum(`${digest}  ${name}\n`, name), digest);
  assert.equal(parseChecksum(`${digest} *${name}\r\n`, name), digest);
  assert.throws(() => parseChecksum(`${digest}  another.zip\n`, name));
  assert.throws(() => parseChecksum(`${digest}  ${name}\n${digest}  ${name}\n`, name));
});
