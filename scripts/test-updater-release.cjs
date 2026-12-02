const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { test } = require("node:test");
const { readVersions, validateVersions } = require("./release.cjs");
const { assemble, checksums, packageName } = require("./updater-release.cjs");

const version = validateVersions(readVersions());

test("the client bundle carries no embedded Dolphin", () => {
  const config = JSON.parse(readFileSync(join(__dirname, "../src-tauri/tauri.conf.json"), "utf8"));
  assert.ok(!(config.bundle.resources || []).some(resource => resource.includes("Dolphin")));
});

function tempDirectory(t) {
  const directory = mkdtempSync(join(tmpdir(), "brawlback-release-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return directory;
}

function zipUnixMode(archive, target) {
  const data = readFileSync(archive);
  let eocd = -1;
  for (let offset = data.length - 22; offset >= Math.max(0, data.length - 22 - 0xffff); --offset) {
    if (data.readUInt32LE(offset) === 0x06054b50) {
      eocd = offset;
      break;
    }
  }
  assert.notEqual(eocd, -1, "ZIP end-of-central-directory record is missing");
  const entryCount = data.readUInt16LE(eocd + 10);
  let offset = data.readUInt32LE(eocd + 16);
  for (let index = 0; index < entryCount; ++index) {
    assert.equal(data.readUInt32LE(offset), 0x02014b50, "invalid ZIP central-directory entry");
    const nameLength = data.readUInt16LE(offset + 28);
    const extraLength = data.readUInt16LE(offset + 30);
    const commentLength = data.readUInt16LE(offset + 32);
    const name = data.subarray(offset + 46, offset + 46 + nameLength).toString("utf8").replaceAll("\\", "/");
    if (name === target) return (data.readUInt32LE(offset + 38) >>> 16) & 0xffff;
    offset += 46 + nameLength + extraLength + commentLength;
  }
  assert.fail(`ZIP entry is missing: ${target}`);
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
  test(`assembles the ${platform} client with its sibling Dolphin and GameConfigs`, (t) => {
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
    mkdirSync(join(dolphin, "User", "Config"), { recursive: true });
    writeFileSync(join(dolphin, "User", "Config", "Logger.ini"), "release default");
    writeFileSync(join(dolphin, "User", "Config", "Dolphin.ini"), "build machine state");
    writeFileSync(join(dolphin, "User", "Config", "GCPadNew.ini"), "build machine controller");
    mkdirSync(join(dolphin, "User", "Cache"), { recursive: true });
    writeFileSync(join(dolphin, "User", "Cache", "runtime.bin"), "build machine cache");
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
    for (const name of launcherNames) writeFileSync(join(directory, "Launcher", name), name);
    writeFileSync(join(directory, "Launcher", "unrelated.txt"), "unrelated");
    const launchers = join(directory, "launcher.zip");
    execFileSync("cmake", ["-E", "tar", "cf", launchers, "--format=zip", "Launcher"], { cwd: directory });
    const download = join(directory, "dolphin.zip");
    execFileSync("cmake", ["-E", "tar", "cf", download, "--format=zip", "Dolphin"], { cwd: directory });
    const archive = assemble(client, download, configs, output, platform, launchers);
    const listing = execFileSync("cmake", ["-E", "tar", "tf", archive], { encoding: "utf8" }).replaceAll("\\", "/");
    for (const entry of [
      `Brawlback Client/${clientName}`,
      `Brawlback Client/Dolphin/${dolphinName}`,
      "Brawlback Client/Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
      "Brawlback Client/GameConfigs/README.md",
      "Brawlback Client/GameConfigs/vbrawl/game.json",
      "Brawlback Client/GameConfigs/vbrawl/codes.ini",
      "Brawlback Client/.brawlback-release.json",
    ]) assert.ok(listing.includes(entry), `missing ${entry}`);
    if (platform === "linux") {
      assert.equal(zipUnixMode(archive, "Brawlback Client/Brawlback.AppImage"), 0o100755);
      assert.equal(zipUnixMode(archive, "Brawlback Client/Dolphin/Dolphin.AppImage"), 0o100755);
    }
    assert.ok(!listing.includes("vBrawl_V4.raw"));
    assert.ok(!listing.includes("personal.raw"));
    assert.ok(!listing.includes("unrelated.txt"));
    execFileSync("cmake", ["-E", "tar", "xf", archive], { cwd: directory });
    const root = join(directory, "Brawlback Client");
    assert.equal(readFileSync(join(root, "Dolphin/User/Config/Logger.ini"), "utf8"), "release default");
    assert.ok(!listing.includes("Dolphin/User/Config/Dolphin.ini"));
    assert.ok(!listing.includes("Dolphin/User/Config/GCPadNew.ini"));
    assert.ok(!listing.includes("Dolphin/User/Cache/runtime.bin"));
    for (const name of launcherNames) {
      assert.equal(readFileSync(join(root, "Dolphin/User/Launcher", name), "utf8"), name);
    }
    const manifest = JSON.parse(readFileSync(join(output, `${platform}.json`), "utf8"));
    assert.equal(manifest.file, packageName(version, platform));
    assert.throws(() => assemble(client, download, configs, output, platform), /Missing vBrawl launcher file/);
    rmSync(join(configs, "vbrawl", "vBrawl_V4.raw"));
    const archiveWithoutSd = assemble(client, download, configs, join(directory, "assets-without-sd"), platform, launchers);
    const listingWithoutSd = execFileSync("cmake", ["-E", "tar", "tf", archiveWithoutSd], { encoding: "utf8" }).replaceAll("\\", "/");
    assert.ok(listingWithoutSd.includes("Brawlback Client/GameConfigs/vbrawl/game.json"));
    assert.ok(!listingWithoutSd.includes("vBrawl_V4.raw"));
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
