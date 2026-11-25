const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");
const { readVersions, validateVersions } = require("./release.cjs");
const { assemble, checksums, collect, completePackageName, packageName } = require("./updater-release.cjs");

const version = validateVersions(readVersions());

test("every CI native bundle stages and embeds the stable Dolphin release", () => {
  const configuration = JSON.parse(readFileSync(join(__dirname, "..", "src-tauri", "tauri.conf.json"), "utf8"));
  assert.ok(configuration.bundle.resources.includes("Dolphin"), "Tauri must embed the staged Dolphin directory");

  const workflow = readFileSync(join(__dirname, "..", ".github", "workflows", "ci.yml"), "utf8");
  const download = workflow.indexOf("- name: Download stable Dolphin release");
  const stage = workflow.indexOf("- name: Stage bundled Dolphin");
  const build = workflow.indexOf("- name: Build application");
  assert.ok(download >= 0 && stage > download && build > stage, "Dolphin must be staged before the native application build");
  assert.doesNotMatch(workflow.slice(download, build), /github\.event_name\s*!=\s*'pull_request'/, "PR builds must not produce a partial native application");
});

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
    names.push(completePackageName(version, platform));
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
  assert.equal(sums.trim().split("\n").length, 7);
  for (const platform of ["windows", "linux", "macos"]) {
    assert.ok(sums.includes(packageName(version, platform)));
    assert.ok(sums.includes(completePackageName(version, platform)));
  }
  assert.equal(checksums(directory, `v${version}`), sums);
});

test("assembles the complete Windows client, Dolphin, and GameConfigs package", (t) => {
  const directory = tempDirectory(t);
  const output = join(directory, "assets");
  const client = join(directory, "brawlback-client.exe");
  const dolphin = join(directory, "Dolphin");
  const configs = join(directory, "game-configs");
  writeFileSync(client, "client");
  mkdirSync(join(dolphin, "User", "Launcher"), { recursive: true });
  mkdirSync(join(dolphin, "Sys"), { recursive: true });
  writeFileSync(join(dolphin, "Dolphin.exe"), "dolphin");
  writeFileSync(join(dolphin, "User", "Launcher", "Project+ Netplay Launcher.dol"), "launcher");
  mkdirSync(configs, { recursive: true });
  writeFileSync(join(configs, "README.md"), "configs");
  mkdirSync(join(configs, "vbrawl"), { recursive: true });
  writeFileSync(join(configs, "vbrawl", "game.json"), JSON.stringify({ schema_version: 2, game_id: "ID-vBrawl Netplay Launcher", revision: 0, sd_card: "vBrawl_V4.raw" }));
  writeFileSync(join(configs, "vbrawl", "codes.ini"), "codes");
  writeFileSync(join(configs, "vbrawl", "vBrawl_V4.raw"), "large sd image fixture");
  mkdirSync(output, { recursive: true });
  writeFileSync(join(output, packageName(version, "windows")), "installer");
  const installerHash = createHash("sha256").update("installer").digest("hex");
  writeFileSync(join(output, "windows.json"), JSON.stringify({
    version,
    platform: "windows",
    assets: [{ file: packageName(version, "windows"), sha256: installerHash }],
  }));
  const archive = assemble(client, dolphin, configs, output, "windows");
  const listing = execFileSync("cmake", ["-E", "tar", "tf", archive], { encoding: "utf8" }).replaceAll("\\", "/");
  for (const entry of [
    "Brawlback Client/Brawlback Client.exe",
    "Brawlback Client/Dolphin/Dolphin.exe",
    "Brawlback Client/Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
    "Brawlback Client/GameConfigs/README.md",
    "Brawlback Client/GameConfigs/vbrawl/game.json",
    "Brawlback Client/GameConfigs/vbrawl/codes.ini",
    "Brawlback Client/.brawlback-release.json",
  ]) assert.ok(listing.includes(entry), `missing ${entry}`);
  assert.ok(!listing.includes("Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw"), "complete package must not contain GameConfig SD images");
  const manifest = JSON.parse(readFileSync(join(output, "windows.json"), "utf8"));
  assert.equal(manifest.assets.length, 2);
  assert.equal(manifest.assets[1].file, completePackageName(version, "windows"));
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
