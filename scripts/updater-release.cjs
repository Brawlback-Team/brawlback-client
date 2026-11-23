const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { readVersions, validateVersions } = require("./release.cjs");

const bundles = {
  windows: [{ directory: "nsis", extension: ".exe" }],
  linux: [{ directory: "appimage", extension: ".AppImage" }],
  macos: [
    { directory: "macos", extension: ".zip" },
    { directory: "dmg", extension: ".dmg" },
  ],
};

function packageName(version, platform, extension = bundles[platform][0].extension) {
  return `Brawlback-${version}-${platform}-x86_64${extension}`;
}

function completePackageName(version, platform) {
  if (!Object.hasOwn(bundles, platform)) throw new Error(`Unsupported release platform: ${platform}`);
  return `Brawlback-${version}-${platform}-x86_64-complete.zip`;
}

function sha256(file) {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function copyInstaller(directory, extension, destination) {
  const installers = fs.readdirSync(directory, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(extension));
  if (installers.length !== 1) {
    throw new Error(`Expected one ${extension} installer in ${directory}`);
  }
  fs.copyFileSync(path.join(directory, installers[0].name), destination);
}

function collect(bundle, output, platform) {
  if (!Object.hasOwn(bundles, platform)) {
    throw new Error(`Unsupported release platform: ${platform}`);
  }
  const version = validateVersions(readVersions());
  fs.mkdirSync(output, { recursive: true });

  const assets = bundles[platform].map(({ directory, extension }) => {
    const file = packageName(version, platform, extension);
    const source = path.join(bundle, directory);
    const destination = path.join(output, file);
    if (extension === ".zip") {
      execFileSync("ditto", ["-c", "-k", "--keepParent", "--norsrc", path.join(source, "Brawlback.app"), destination]);
    } else {
      copyInstaller(source, extension, destination);
    }
    return { file, sha256: sha256(destination) };
  });

  fs.writeFileSync(path.join(output, `${platform}.json`), JSON.stringify({ version, platform, assets }));
}

function requirePath(value, kind, description) {
  let stat;
  try { stat = fs.statSync(value); } catch { throw new Error(`Missing ${description}: ${value}`); }
  if ((kind === "file" && !stat.isFile()) || (kind === "directory" && !stat.isDirectory())) {
    throw new Error(`Invalid ${description}: ${value}`);
  }
}

/**
 * GameConfig manifests ship in every complete client, but large SD images do not. The manifest
 * keeps naming the image so the normal GameConfig resolver marks that game unavailable until the
 * player supplies the file. Removing only manifest-declared SD files avoids treating every .raw
 * file as an SD card (GameCube memory cards use the same extension).
 */
function copyGameConfigsWithoutSdImages(source, destination) {
  fs.cpSync(source, destination, { recursive: true, force: true });
  for (const entry of fs.readdirSync(destination, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const configDirectory = path.join(destination, entry.name);
    const manifestPath = path.join(configDirectory, "game.json");
    if (!fs.existsSync(manifestPath)) continue;
    const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
    if (typeof manifest.sd_card !== "string" || manifest.sd_card.length === 0 || path.isAbsolute(manifest.sd_card)) continue;
    const sdCard = path.resolve(configDirectory, manifest.sd_card);
    const relative = path.relative(configDirectory, sdCard);
    if (relative.startsWith("..") || path.isAbsolute(relative)) {
      throw new Error(`GameConfig ${entry.name} has an SD card path outside its directory`);
    }
    fs.rmSync(sdCard, { force: true });
  }
}

function assemble(client, dolphin, gameConfigs, output, platform, dolphinMetadata) {
  if (!Object.hasOwn(bundles, platform)) throw new Error(`Unsupported release platform: ${platform}`);
  const version = validateVersions(readVersions());
  requirePath(client, platform === "macos" ? "directory" : "file", "client application");
  requirePath(dolphin, "directory", "Dolphin package");
  requirePath(gameConfigs, "directory", "GameConfigs");
  requirePath(dolphinMetadata, "file", "Dolphin release metadata");

  const dolphinExecutable = {
    windows: "Dolphin.exe",
    linux: "Dolphin.AppImage",
    macos: "Dolphin.app/Contents/MacOS/Dolphin",
  }[platform];
  requirePath(path.join(dolphin, dolphinExecutable), "file", "Dolphin executable");
  requirePath(path.join(dolphin, "User", "Launcher", "Project+ Netplay Launcher.dol"), "file", "Project+ launcher");

  const work = fs.mkdtempSync(path.join(os.tmpdir(), "brawlback-complete-release-"));
  const root = path.join(work, "Brawlback Client");
  fs.mkdirSync(root, { recursive: true });
  try {
    const clientDestination = {
      windows: "Brawlback Client.exe",
      linux: "Brawlback.AppImage",
      macos: "Brawlback.app",
    }[platform];
    fs.cpSync(client, path.join(root, clientDestination), { recursive: true, force: true });
    fs.cpSync(dolphin, path.join(root, "Dolphin"), { recursive: true, force: true });
    copyGameConfigsWithoutSdImages(gameConfigs, path.join(root, "GameConfigs"));
    const component = JSON.parse(fs.readFileSync(dolphinMetadata, "utf8"));
    fs.writeFileSync(path.join(root, ".brawlback-release.json"), `${JSON.stringify({
      version,
      platform,
      architecture: "x86_64",
      dolphin: component,
    }, null, 2)}\n`);

    fs.mkdirSync(output, { recursive: true });
    const filename = completePackageName(version, platform);
    const archive = path.join(path.resolve(output), filename);
    execFileSync("cmake", ["-E", "tar", "cf", archive, "--format=zip", "Brawlback Client"], {
      cwd: work,
      stdio: "inherit",
    });
    const manifestPath = path.join(output, `${platform}.json`);
    const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
    manifest.assets.push({ file: filename, sha256: sha256(archive) });
    fs.writeFileSync(manifestPath, JSON.stringify(manifest));
    return archive;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

function checksums(directory, tag) {
  const version = validateVersions(readVersions(), tag);
  const lines = [];
  for (const [platform, packages] of Object.entries(bundles)) {
    const manifest = JSON.parse(fs.readFileSync(path.join(directory, `${platform}.json`), "utf8"));
    const expected = [
      ...packages.map(({ extension }) => packageName(version, platform, extension)),
      completePackageName(version, platform),
    ];
    if (manifest.version !== version || manifest.platform !== platform || manifest.assets.length !== expected.length) {
      throw new Error(`Invalid ${platform} artifact metadata`);
    }
    for (const name of expected) {
      const matches = manifest.assets.filter((asset) => asset.file === name);
      if (matches.length !== 1) {
        throw new Error(`Expected ${name} in ${platform} artifact metadata`);
      }
      const asset = matches[0];
      const file = path.join(directory, name);
      if (fs.statSync(file).size === 0 || sha256(file) !== asset.sha256) {
        throw new Error(`Corrupt release artifact: ${name}`);
      }
      lines.push(`${asset.sha256}  ${name}`);
    }
  }
  return lines.join("\n") + "\n";
}

module.exports = { assemble, collect, checksums, completePackageName, copyGameConfigsWithoutSdImages, packageName };

if (require.main === module) {
  const [command, directory, output, platform] = process.argv.slice(2);
  if (command === "collect") {
    collect(directory, output, platform);
  } else if (command === "assemble") {
    const [client, dolphin, gameConfigs, destination, targetPlatform, metadata] = process.argv.slice(3);
    assemble(client, dolphin, gameConfigs, destination, targetPlatform, metadata);
  } else if (command === "checksums") {
    fs.writeFileSync(path.join(directory, "SHA256SUMS"), checksums(directory, process.env.RELEASE_TAG));
  } else {
    throw new Error("Expected collect or checksums");
  }
}
