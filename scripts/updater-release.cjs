const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { readVersions, validateVersions } = require("./release.cjs");

const platforms = ["windows", "linux", "macos"];

function packageName(version, platform) {
  if (!platforms.includes(platform)) throw new Error(`Unsupported release platform: ${platform}`);
  return `Brawlback-${version}-${platform}-x86_64-portable.zip`;
}

function sha256(file) {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function requirePath(value, kind, description) {
  let stat;
  try { stat = fs.statSync(value); } catch { throw new Error(`Missing ${description}: ${value}`); }
  if ((kind === "file" && (!stat.isFile() || stat.size === 0)) || (kind === "directory" && !stat.isDirectory())) {
    throw new Error(`Invalid ${description}: ${value}`);
  }
}

function copyGameConfigs(source, destination) {
  const vbrawlSd = path.resolve(source, "vbrawl", "vBrawl_V4.raw");
  requirePath(vbrawlSd, "file", "vBrawl SD image");
  const sdImages = new Set();
  for (const entry of fs.readdirSync(source, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const configDirectory = path.resolve(source, entry.name);
    const manifestPath = path.join(configDirectory, "game.json");
    if (!fs.existsSync(manifestPath)) continue;
    const { sd_card } = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
    if (typeof sd_card !== "string" || !sd_card || path.isAbsolute(sd_card)) continue;
    const image = path.resolve(configDirectory, sd_card);
    if (!image.startsWith(configDirectory + path.sep)) {
      throw new Error(`GameConfig ${entry.name} has an SD card path outside its directory`);
    }
    if (image !== vbrawlSd) sdImages.add(image);
  }
  fs.cpSync(source, destination, {
    recursive: true,
    verbatimSymlinks: true,
    filter: file => !sdImages.has(path.resolve(file)),
  });
}

function installVbrawlLaunchers(userDirectory, archive) {
  const files = ["Netplay", "Offline"].flatMap(mode =>
    ["dol", "png", "xml"].map(ext => `Launcher/vBrawl ${mode} Launcher.${ext}`));
  if (archive) {
    execFileSync("cmake", ["-E", "tar", "xf", path.resolve(archive), ...files], { cwd: userDirectory });
  }
  for (const file of files) requirePath(path.join(userDirectory, file), "file", "vBrawl launcher file");
}

function assemble(client, dolphin, gameConfigs, output, platform, launcherArchive) {
  const version = validateVersions(readVersions());
  requirePath(client, platform === "macos" ? "directory" : "file", "client application");
  requirePath(gameConfigs, "directory", "GameConfigs");
  const dolphinExecutable = {
    windows: "Dolphin.exe",
    linux: "Dolphin.AppImage",
    macos: "Dolphin.app/Contents/MacOS/Dolphin",
  }[platform];
  const work = fs.mkdtempSync(path.join(os.tmpdir(), "brawlback-complete-release-"));
  const root = path.join(work, "Brawlback Client");
  fs.mkdirSync(root, { recursive: true });
  try {
    const clientDestination = {
      windows: "Brawlback Client.exe",
      linux: "Brawlback.AppImage",
      macos: "Brawlback.app",
    }[platform];
    const packagedClient = path.join(root, clientDestination);
    const packagedDolphin = path.join(root, "Dolphin");
    fs.cpSync(client, packagedClient, { recursive: true, verbatimSymlinks: true });
    if (fs.statSync(dolphin).isDirectory()) {
      fs.cpSync(dolphin, packagedDolphin, { recursive: true, verbatimSymlinks: true });
    } else {
      execFileSync("cmake", ["-E", "tar", "xf", path.resolve(dolphin)], { cwd: root });
    }
    const emulator = path.join(packagedDolphin, dolphinExecutable);
    requirePath(emulator, "file", "Dolphin executable");
    requirePath(path.join(packagedDolphin, "User", "Launcher", "Project+ Netplay Launcher.dol"), "file", "Project+ launcher");
    installVbrawlLaunchers(path.join(packagedDolphin, "User"), launcherArchive);
    if (platform === "linux") {
      fs.chmodSync(packagedClient, 0o755);
      fs.chmodSync(emulator, 0o755);
    }
    copyGameConfigs(gameConfigs, path.join(root, "GameConfigs"));
    fs.writeFileSync(path.join(root, ".brawlback-release.json"), `${JSON.stringify({
      version,
      platform,
      architecture: "x86_64",
    }, null, 2)}\n`);

    fs.mkdirSync(output, { recursive: true });
    const filename = packageName(version, platform);
    const archive = path.join(path.resolve(output), filename);
    execFileSync("cmake", ["-E", "tar", "cf", archive, "--format=zip", "Brawlback Client"], {
      cwd: work,
      stdio: "inherit",
    });
    fs.writeFileSync(path.join(output, `${platform}.json`), JSON.stringify({ version, platform, file: filename, sha256: sha256(archive) }));
    return archive;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

function packageRelease(release, dolphin, output, platform, launcherArchive) {
  let client;
  switch (platform) {
    case "windows":
      client = path.join(release, "brawlback-client.exe");
      break;
    case "linux": {
      const directory = path.join(release, "bundle", "appimage");
      const images = fs.readdirSync(directory).filter(name => name.endsWith(".AppImage"));
      if (images.length !== 1) throw new Error(`Expected one client AppImage in ${directory}`);
      client = path.join(directory, images[0]);
      break;
    }
    case "macos":
      client = path.join(release, "bundle", "macos", "Brawlback.app");
      break;
    default:
      throw new Error(`Unsupported release platform: ${platform}`);
  }
  return assemble(client, dolphin, path.join(__dirname, "..", "game-configs"), output, platform, launcherArchive);
}

function checksums(directory, tag) {
  const version = validateVersions(readVersions(), tag);
  const lines = [];
  for (const platform of platforms) {
    const name = packageName(version, platform);
    const asset = JSON.parse(fs.readFileSync(path.join(directory, `${platform}.json`), "utf8"));
    if (asset.version !== version || asset.platform !== platform || asset.file !== name) {
      throw new Error(`Invalid ${platform} artifact metadata`);
    }
    const file = path.join(directory, name);
    if (!fs.statSync(file).size || sha256(file) !== asset.sha256) throw new Error(`Corrupt release artifact: ${name}`);
    lines.push(`${asset.sha256}  ${name}`);
  }
  return lines.join("\n") + "\n";
}

module.exports = { assemble, checksums, packageName };

if (require.main === module) {
  const [command, ...args] = process.argv.slice(2);
  if (command === "package") {
    packageRelease(...args);
  } else if (command === "assemble") {
    assemble(...args);
  } else if (command === "checksums") {
    fs.writeFileSync(path.join(args[0], "SHA256SUMS"), checksums(args[0], process.env.RELEASE_TAG));
  } else {
    throw new Error("Expected package, assemble, or checksums");
  }
}
