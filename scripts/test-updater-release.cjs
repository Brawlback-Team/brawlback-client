const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync
} = require('node:fs');
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");
const { readVersions, validateVersions } = require("./release.cjs");
const {assemble, checksums, packageName, prepareMacRuntime} =
    require('./updater-release.cjs');

const version = validateVersions(readVersions());

test('only the macOS bundle embeds the runtime', () => {
  const config = JSON.parse(readFileSync(join(__dirname, "../src-tauri/tauri.conf.json"), "utf8"));
  assert.equal(
      config.bundle.macOS.files['Resources/brawlback-runtime.zip'],
      'target/brawlback-runtime.zip');
  assert.ok(!(config.bundle.resources || []).some(resource => resource.includes("Dolphin")));
});

function tempDirectory(t) {
  const directory = mkdtempSync(join(tmpdir(), "brawlback-release-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return directory;
}

function fixture(t) {
  const directory = tempDirectory(t);
  for (const platform of ["windows", "linux", "macos"]) {
    const file = packageName(version, platform);
    const data = `package for ${file}`;
    writeFileSync(join(directory, file), data);
    const sha256 = createHash("sha256").update(data).digest("hex");
    writeFileSync(join(directory, `${platform}.json`), JSON.stringify({ version, platform, file, sha256 }));
  }
  return directory;
}

test("complete release checksums are repeatable and cover all three portable packages", (t) => {
  const directory = fixture(t);
  const sums = checksums(directory, `v${version}`);
  assert.equal(sums.trim().split("\n").length, 3);
  for (const platform of ["windows", "linux", "macos"]) {
    assert.ok(sums.includes(packageName(version, platform)));
  }
  assert.equal(checksums(directory, `v${version}`), sums);
});

for (const [platform, clientName, dolphinName] of [
  ["windows", "Brawlback Client.exe", "Dolphin.exe"],
  ["linux", "Brawlback.AppImage", "Dolphin.AppImage"],
  ["macos", "Brawlback.app", "Dolphin.app/Contents/MacOS/Dolphin"],
]) {
  test(`packages the ${platform} client with Dolphin and GameConfigs`, (t) => {
    const directory = tempDirectory(t);
    const output = join(directory, "assets");
    const client = join(directory, clientName);
    const dolphin = join(directory, "Dolphin");
    const configs = join(directory, "game-configs");
    if (platform === "macos") {
      mkdirSync(join(client, "Contents/MacOS"), { recursive: true });
      writeFileSync(join(client, "Contents/MacOS/client"), "client");
      mkdirSync(join(dolphin, "Dolphin.app/Contents/MacOS"), { recursive: true });
    } else {
      writeFileSync(client, "client");
    }
    mkdirSync(join(dolphin, "User", "Launcher"), { recursive: true });
    mkdirSync(join(dolphin, "Sys"), { recursive: true });
    writeFileSync(join(dolphin, dolphinName), "dolphin");
    writeFileSync(join(dolphin, "User", "Launcher", "Project+ Netplay Launcher.dol"), "launcher");
    mkdirSync(configs, { recursive: true });
    writeFileSync(join(configs, "README.md"), "configs");
    mkdirSync(join(configs, "vbrawl"), { recursive: true });
    writeFileSync(join(configs, "vbrawl", "game.json"), JSON.stringify({ schema_version: 2, game_id: "ID-vBrawl Netplay Launcher", revision: 0, sd_card: "vBrawl_V4.raw" }));
    writeFileSync(join(configs, "vbrawl", "codes.ini"), "codes");
    writeFileSync(join(configs, "vbrawl", "vBrawl_V4.raw"), "vBrawl SD");
    mkdirSync(join(configs, "custom"));
    writeFileSync(join(configs, "custom", "game.json"), JSON.stringify({ sd_card: "personal.raw" }));
    writeFileSync(join(configs, "custom", "personal.raw"), "local player file");
    const launcherNames = [
      "vBrawl Netplay Launcher.dol", "vBrawl Netplay Launcher.png", "vBrawl Netplay Launcher.xml",
      "vBrawl Offline Launcher.dol", "vBrawl Offline Launcher.png", "vBrawl Offline Launcher.xml",
    ];
    mkdirSync(join(directory, "Launcher"));
    for (const name of launcherNames)
      writeFileSync(join(directory, 'Launcher', name), name);
    writeFileSync(join(directory, "Launcher", "unrelated.txt"), "unrelated");
    const launchers = join(directory, "launcher.zip");
    execFileSync("cmake", ["-E", "tar", "cf", launchers, "--format=zip", "Launcher"], { cwd: directory });
    const download = join(directory, "dolphin.zip");
    execFileSync("cmake", ["-E", "tar", "cf", download, "--format=zip", "Dolphin"], { cwd: directory });
    const runtime = join(client, 'Contents/Resources/brawlback-runtime.zip');
    if (platform === 'macos') {
      assert.throws(
          () => assemble(client, download, configs, output, platform),
          /Missing embedded macOS runtime/);
      prepareMacRuntime(download, configs, runtime, launchers);
    }
    const archive = assemble(client, download, configs, output, platform, launchers);
    const root = join(directory, 'Brawlback Client');
    execFileSync('cmake', ['-E', 'tar', 'xf', archive], {cwd: directory});
    const manifest =
        JSON.parse(readFileSync(join(output, `${platform}.json`), 'utf8'));
    const architecture = platform === 'macos' ? 'universal' : 'x86_64';
    assert.equal(
        manifest.file,
        `Brawlback-${version}-${platform}-${architecture}-portable.zip`);
    const marker = join(root, '.brawlback-release.json');
    assert.deepEqual(
        JSON.parse(readFileSync(marker, 'utf8')),
        {version, platform, architecture});
    let payload = root;
    assert.ok(existsSync(join(root, clientName)));
    if (platform === 'macos') {
      assert.ok(!existsSync(join(root, 'Dolphin')));
      assert.ok(!existsSync(join(root, 'GameConfigs')));
      const embedded =
          join(root, clientName, 'Contents/Resources/brawlback-runtime.zip');
      execFileSync('cmake', ['-E', 'tar', 'xf', embedded], {cwd: directory});
      payload = join(directory, 'Runtime');
    }
    const files = [
      `Dolphin/${dolphinName}`,
      'Dolphin/User/Launcher/Project+ Netplay Launcher.dol',
      'GameConfigs/README.md',
      'GameConfigs/vbrawl/game.json',
      'GameConfigs/vbrawl/codes.ini',
    ];
    for (const file of files) {
      assert.ok(existsSync(join(payload, file)), `missing ${file}`);
    }
    assert.ok(!existsSync(join(payload, 'GameConfigs/custom/personal.raw')));
    assert.ok(
        !existsSync(join(payload, 'Dolphin/User/Launcher/unrelated.txt')));
    assert.equal(
        readFileSync(join(payload, 'GameConfigs/vbrawl/vBrawl_V4.raw'), 'utf8'),
        'vBrawl SD');
    for (const name of launcherNames) {
      assert.equal(
          readFileSync(join(payload, 'Dolphin/User/Launcher', name), 'utf8'),
          name);
    }
    const build = (launcher) => platform === 'macos' ?
        prepareMacRuntime(download, configs, runtime, launcher) :
        assemble(client, download, configs, output, platform, launcher);
    assert.throws(() => build(), /Missing vBrawl launcher file/);
    rmSync(join(configs, "vbrawl", "vBrawl_V4.raw"));
    assert.throws(() => build(launchers), /Missing vBrawl SD image/);
  });
}

for (const scenario of ["missing platform", "corrupt package", "wrong version", "missing ZIP", "wrong tag"]) {
  test(`refuses publication: ${scenario}`, (t) => {
    const output = fixture(t);
    if (scenario === "missing platform") rmSync(join(output, "linux.json"));
    if (scenario === "corrupt package") writeFileSync(join(output, packageName(version, "windows")), "bad");
    if (scenario === "missing ZIP") rmSync(join(output, packageName(version, "macos")));
    if (scenario === "wrong version") {
      const file = join(output, "windows.json");
      const manifest = JSON.parse(readFileSync(file, "utf8"));
      writeFileSync(file, JSON.stringify({ ...manifest, version: "999.0.0" }));
    }
    const tag = scenario === "wrong tag" ? "v999.0.0" : `v${version}`;
    assert.throws(() => checksums(output, tag));
  });
}
