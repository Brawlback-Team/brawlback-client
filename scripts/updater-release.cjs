const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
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

function checksums(directory, tag) {
  const version = validateVersions(readVersions(), tag);
  const lines = [];
  for (const [platform, packages] of Object.entries(bundles)) {
    const manifest = JSON.parse(fs.readFileSync(path.join(directory, `${platform}.json`), "utf8"));
    if (manifest.version !== version || manifest.platform !== platform || manifest.assets.length !== packages.length) {
      throw new Error(`Invalid ${platform} artifact metadata`);
    }
    for (const [index, { extension }] of packages.entries()) {
      const name = packageName(version, platform, extension);
      const asset = manifest.assets[index];
      if (asset.file !== name) {
        throw new Error(`Expected ${name} in ${platform} artifact metadata`);
      }
      const file = path.join(directory, name);
      if (fs.statSync(file).size === 0 || sha256(file) !== asset.sha256) {
        throw new Error(`Corrupt release artifact: ${name}`);
      }
      lines.push(`${asset.sha256}  ${name}`);
    }
  }
  return lines.join("\n") + "\n";
}

module.exports = { collect, checksums, packageName };

if (require.main === module) {
  const [command, directory, output, platform] = process.argv.slice(2);
  if (command === "collect") {
    collect(directory, output, platform);
  } else if (command === "checksums") {
    fs.writeFileSync(path.join(directory, "SHA256SUMS"), checksums(directory, process.env.RELEASE_TAG));
  } else {
    throw new Error("Expected collect or checksums");
  }
}
