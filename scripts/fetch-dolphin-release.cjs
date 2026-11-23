const { createHash } = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");

const PLATFORM_ASSETS = {
  windows: "Brawlback-Dolphin-Windows-x86_64.zip",
  linux: "Brawlback-Dolphin-Linux-x86_64.zip",
  macos: "Brawlback-Dolphin-macOS-x86_64.zip",
};

function readLock(file = path.resolve(__dirname, "../release/dolphin-release.json")) {
  const lock = JSON.parse(fs.readFileSync(file, "utf8"));
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(lock.repository ?? "")) {
    throw new Error("Dolphin release repository must be owner/repository");
  }
  if (!/^[A-Za-z0-9_.-]+$/.test(lock.tag ?? "")) {
    throw new Error("Dolphin release tag must be an exact tag, not latest");
  }
  if (!/^[0-9a-f]{40}$/i.test(lock.commit ?? "")) {
    throw new Error("Dolphin release commit must be a full Git commit SHA");
  }
  return lock;
}

function assetName(platform) {
  const name = PLATFORM_ASSETS[platform];
  if (!name) throw new Error(`Unsupported Dolphin release platform: ${platform}`);
  return name;
}

function parseChecksum(text, filename) {
  const matches = text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean).filter((line) => {
    const [, file = ""] = line.split(/\s+/, 2);
    return file.replace(/^\*/, "") === filename;
  });
  if (matches.length !== 1) throw new Error(`Checksum does not identify ${filename}`);
  const [digest] = matches[0].split(/\s+/, 1);
  if (!/^[0-9a-f]{64}$/i.test(digest)) throw new Error(`Invalid SHA-256 for ${filename}`);
  return digest.toLowerCase();
}

function sha256(data) {
  return createHash("sha256").update(data).digest("hex");
}

async function verifyTag(lock) {
  const headers = { Accept: "application/vnd.github+json", "User-Agent": "Brawlback-client-release" };
  const token = process.env.BRAWLBACK_DOLPHIN_GITHUB_TOKEN?.trim();
  if (token) headers.Authorization = `Bearer ${token}`;
  const refUrl = `https://api.github.com/repos/${lock.repository}/git/ref/tags/${encodeURIComponent(lock.tag)}`;
  const refResponse = await fetch(refUrl, { headers });
  if (!refResponse.ok) throw new Error(`Could not resolve Dolphin tag ${lock.tag}: HTTP ${refResponse.status}`);
  let object = (await refResponse.json()).object;
  for (let depth = 0; object?.type === "tag" && depth < 4; depth += 1) {
    const tagResponse = await fetch(object.url, { headers });
    if (!tagResponse.ok) throw new Error(`Could not resolve annotated Dolphin tag: HTTP ${tagResponse.status}`);
    object = (await tagResponse.json()).object;
  }
  if (object?.type !== "commit" || object.sha !== lock.commit) {
    throw new Error(`Dolphin tag ${lock.tag} does not resolve to pinned commit ${lock.commit}`);
  }
}

async function download(platform, output, lockFile) {
  const lock = readLock(lockFile);
  await verifyTag(lock);
  const filename = assetName(platform);
  const base = `https://github.com/${lock.repository}/releases/download/${encodeURIComponent(lock.tag)}`;
  const archiveUrl = `${base}/${filename}`;
  const checksumUrl = `${archiveUrl}.sha256`;
  const [archiveResponse, checksumResponse] = await Promise.all([
    fetch(archiveUrl, { redirect: "follow" }),
    fetch(checksumUrl, { redirect: "follow" }),
  ]);
  if (!archiveResponse.ok) throw new Error(`Could not download ${archiveUrl}: HTTP ${archiveResponse.status}`);
  if (!checksumResponse.ok) throw new Error(`Could not download ${checksumUrl}: HTTP ${checksumResponse.status}`);
  const data = Buffer.from(await archiveResponse.arrayBuffer());
  const expected = parseChecksum(await checksumResponse.text(), filename);
  const actual = sha256(data);
  if (actual !== expected) throw new Error(`Dolphin release checksum mismatch for ${filename}`);
  fs.mkdirSync(output, { recursive: true });
  const archive = path.join(output, filename);
  fs.writeFileSync(archive, data);
  const metadata = {
    repository: lock.repository,
    tag: lock.tag,
    commit: lock.commit,
    asset: filename,
    sha256: actual,
    size: data.length,
  };
  const metadataPath = path.join(output, "dolphin-release.json");
  fs.writeFileSync(metadataPath, `${JSON.stringify(metadata, null, 2)}\n`);
  return { archive, metadata: metadataPath };
}

module.exports = { PLATFORM_ASSETS, assetName, download, parseChecksum, readLock, sha256, verifyTag };

if (require.main === module) {
  const [platform, output, lockFile] = process.argv.slice(2);
  download(platform, output, lockFile).then(({ archive, metadata }) => {
    if (process.env.GITHUB_OUTPUT) {
      fs.appendFileSync(process.env.GITHUB_OUTPUT, `archive=${path.resolve(archive)}\nmetadata=${path.resolve(metadata)}\n`);
    } else {
      console.log(JSON.stringify({ archive: path.resolve(archive), metadata: path.resolve(metadata) }));
    }
  }).catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
