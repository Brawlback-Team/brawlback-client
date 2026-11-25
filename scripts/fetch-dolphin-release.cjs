const fs = require("node:fs");
const path = require("node:path");

const REPOSITORY = "Brawlback-Team/Brawlback-Dolphin";
const RELEASE_TAG = "stable";
const PLATFORM_ASSETS = {
  windows: "Brawlback-Dolphin-Windows-x86_64.zip",
  linux: "Brawlback-Dolphin-Linux-x86_64.zip",
  macos: "Brawlback-Dolphin-macOS-x86_64.zip",
};

function assetName(platform) {
  const name = PLATFORM_ASSETS[platform];
  if (!name) throw new Error(`Unsupported Dolphin release platform: ${platform}`);
  return name;
}

function releaseUrl(platform) {
  return `https://github.com/${REPOSITORY}/releases/download/${RELEASE_TAG}/${assetName(platform)}`;
}

async function download(platform, output) {
  const filename = assetName(platform);
  const url = releaseUrl(platform);
  const response = await fetch(url, {
    redirect: "follow",
    headers: { "User-Agent": "Brawlback-client-build" },
  });
  if (!response.ok) throw new Error(`Could not download ${url}: HTTP ${response.status}`);

  const data = Buffer.from(await response.arrayBuffer());
  if (data.length === 0) throw new Error(`Downloaded Dolphin package is empty: ${filename}`);
  fs.mkdirSync(output, { recursive: true });
  const archive = path.join(output, filename);
  fs.writeFileSync(archive, data);
  return { archive };
}

module.exports = { PLATFORM_ASSETS, REPOSITORY, RELEASE_TAG, assetName, download, releaseUrl };

if (require.main === module) {
  const [platform, output] = process.argv.slice(2);
  download(platform, output).then(({ archive }) => {
    if (process.env.GITHUB_OUTPUT) {
      fs.appendFileSync(process.env.GITHUB_OUTPUT, `archive=${path.resolve(archive)}\n`);
    } else {
      console.log(path.resolve(archive));
    }
  }).catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
