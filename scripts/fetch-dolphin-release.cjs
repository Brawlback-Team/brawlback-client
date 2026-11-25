const fs = require("node:fs");
const path = require("node:path");

const DEFAULT_REPOSITORY = "Brawlback-Team/Brawlback-Dolphin";
const DEFAULT_RELEASE_TAG = "stable";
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

function releaseSource(overrides = {}) {
  const repository = overrides.repository
    || process.env.DOLPHIN_RELEASE_REPOSITORY
    || DEFAULT_REPOSITORY;
  const tag = overrides.tag
    || process.env.DOLPHIN_RELEASE_TAG
    || DEFAULT_RELEASE_TAG;
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repository)) {
    throw new Error(`Invalid Dolphin release repository: ${repository}`);
  }
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(tag)) {
    throw new Error(`Invalid Dolphin release tag: ${tag}`);
  }
  return { repository, tag };
}

function releaseUrl(platform, overrides) {
  const { repository, tag } = releaseSource(overrides);
  return `https://github.com/${repository}/releases/download/${tag}/${assetName(platform)}`;
}

async function download(platform, output, overrides) {
  const filename = assetName(platform);
  const headers = { "User-Agent": "Brawlback-client-build" };
  let url = releaseUrl(platform, overrides);
  const token = process.env.CI_PAT?.trim();
  if (token) {
    const { repository, tag } = releaseSource(overrides);
    const releases = `https://api.github.com/repos/${repository}/releases`;
    headers.Authorization = `Bearer ${token}`;
    const release = await fetch(`${releases}/tags/${tag}`, { headers });
    if (!release.ok) throw new Error(`Could not read ${repository} release ${tag}: HTTP ${release.status}`);
    const { assets } = await release.json();
    const asset = assets.find((entry) => entry.name === filename);
    if (!asset) throw new Error(`Missing ${filename} in ${repository} release ${tag}`);
    url = `${releases}/assets/${asset.id}`;
    headers.Accept = "application/octet-stream";
  }
  const response = await fetch(url, { headers });
  if (!response.ok) throw new Error(`Could not download ${url}: HTTP ${response.status}`);

  const data = Buffer.from(await response.arrayBuffer());
  if (data.length === 0) throw new Error(`Downloaded Dolphin package is empty: ${filename}`);
  fs.mkdirSync(output, { recursive: true });
  const archive = path.join(output, filename);
  fs.writeFileSync(archive, data);
  return { archive };
}

module.exports = {
  DEFAULT_RELEASE_TAG,
  DEFAULT_REPOSITORY,
  PLATFORM_ASSETS,
  assetName,
  download,
  releaseSource,
  releaseUrl,
};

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
