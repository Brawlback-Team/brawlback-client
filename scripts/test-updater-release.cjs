const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");
const { readVersions, validateVersions } = require("./release.cjs");
const { checksums, collect, packageName } = require("./updater-release.cjs");

const version = validateVersions(readVersions());

function tempDirectory(t) {
  const directory = mkdtempSync(join(tmpdir(), "brawlback-release-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return directory;
}

function fixture(t) {
  const directory = tempDirectory(t);
  for (const platform of ["windows", "linux", "macos"]) {
    const names = [packageName(version, platform)];
    if (platform === "macos") names.push(`Brawlback-${version}-macos-x86_64.dmg`);
    const assets = names.map((file) => {
      const data = `package for ${file}`;
      writeFileSync(join(directory, file), data);
      return { file, sha256: createHash("sha256").update(data).digest("hex") };
    });
    writeFileSync(join(directory, `${platform}.json`), JSON.stringify({ version, platform, assets }));
  }
  return directory;
}

test("complete release checksums are repeatable and cover all installers", (t) => {
  const directory = fixture(t);
  const sums = checksums(directory, `v${version}`);
  assert.equal(sums.trim().split("\n").length, 4);
  for (const platform of ["windows", "linux", "macos"]) {
    assert.ok(sums.includes(packageName(version, platform)));
  }
  assert.equal(checksums(directory, `v${version}`), sums);
});

test("collects the unsigned Windows installer from the NSIS bundle", (t) => {
  const directory = tempDirectory(t);
  const bundle = join(directory, "bundle");
  const output = join(directory, "assets");
  mkdirSync(join(bundle, "nsis"), { recursive: true });
  writeFileSync(join(bundle, "nsis", "setup.exe"), "installer");
  writeFileSync(join(bundle, "other.exe"), "unrelated");
  collect(bundle, output, "windows");
  assert.equal(readFileSync(join(output, packageName(version, "windows")), "utf8"), "installer");
});

for (const scenario of ["missing platform", "corrupt package", "wrong version", "missing installer", "wrong tag"]) {
  test(`refuses publication: ${scenario}`, (t) => {
    const output = fixture(t);
    if (scenario === "missing platform") rmSync(join(output, "linux.json"));
    if (scenario === "corrupt package") writeFileSync(join(output, packageName(version, "windows")), "bad");
    if (scenario === "missing installer") rmSync(join(output, `Brawlback-${version}-macos-x86_64.dmg`));
    if (scenario === "wrong version") {
      const file = join(output, "windows.json");
      const manifest = JSON.parse(readFileSync(file, "utf8"));
      writeFileSync(file, JSON.stringify({ ...manifest, version: "999.0.0" }));
    }
    const tag = scenario === "wrong tag" ? "v999.0.0" : `v${version}`;
    assert.throws(() => checksums(output, tag));
  });
}
