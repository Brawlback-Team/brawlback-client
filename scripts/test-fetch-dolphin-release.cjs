const assert = require("node:assert/strict");
const { mkdtempSync, readFileSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");
const {
  DEFAULT_RELEASE_TAG,
  DEFAULT_REPOSITORY,
  assetName,
  download,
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

test("a private release uses the token for both the tag lookup and the matching asset", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "dolphin-private-"));
  const previousToken = process.env.CI_PAT;
  process.env.CI_PAT = "test-token";
  t.after(() => {
    if (previousToken === undefined) delete process.env.CI_PAT;
    else process.env.CI_PAT = previousToken;
    rmSync(dir, { recursive: true, force: true });
  });
  const repository = "Example/Brawlback-Dolphin";
  const releases = `https://api.github.com/repos/${repository}/releases`;
  const filename = assetName("macos");
  const requests = [];
  t.mock.method(globalThis, "fetch", async (url, { headers }) => {
    requests.push(url);
    assert.equal(headers.Authorization, "Bearer test-token");
    if (url === `${releases}/tags/testing`) {
      return Response.json({ assets: [{ name: assetName("windows"), id: 1 }, { name: filename, id: 2 }] });
    }
    assert.equal(url, `${releases}/assets/2`);
    assert.equal(headers.Accept, "application/octet-stream");
    return new Response("Dolphin ZIP");
  });
  const { archive } = await download("macos", dir, { repository, tag: "testing" });
  assert.deepEqual(requests, [`${releases}/tags/testing`, `${releases}/assets/2`]);
  assert.equal(archive, join(dir, filename));
  assert.equal(readFileSync(archive, "utf8"), "Dolphin ZIP");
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
