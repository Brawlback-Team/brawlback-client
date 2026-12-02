import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { spawn, spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import ts from "typescript";

const httpServerUrl = process.argv[2];
const validatorPath = process.argv[3];
const matchmakingGame = process.argv[4] ?? "project-plus";
const playerCount = Number(process.argv[5] ?? 2);
const dolphinValidatorPath = process.argv[6];
const projectPlusSdPath = process.argv[7];
assert.ok(httpServerUrl, "Usage: test-local-matchmaking.mjs <http-server-url> <client-validator-path>");
assert.ok(validatorPath, "A built Brawlback client executable is required");
assert.ok(dolphinValidatorPath, "A packaged Dolphin executable is required");
assert.ok(playerCount === 2 || playerCount === 4, "Player count must be 2 or 4");

async function importProductionTypeScript(relativePath) {
  const source = await readFile(new URL(relativePath, import.meta.url), "utf8");
  const compiled = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
    fileName: relativePath,
    reportDiagnostics: true,
  });
  assert.deepEqual(compiled.diagnostics ?? [], [], `${relativePath} must transpile without diagnostics`);
  return import(`data:text/javascript;base64,${Buffer.from(compiled.outputText).toString("base64")}`);
}

// These are the production functions imported by App.tsx and services/native.ts. The test does
// not implement its own HTTP, WebSocket parsing, queue envelope, or native launch envelope.
const [api, matchmaking, launchContract] = await Promise.all([
  importProductionTypeScript("../src/api.ts"),
  importProductionTypeScript("../src/matchmaking-contract.ts"),
  importProductionTypeScript("../src/launch-contract.ts"),
]);

const serverUrl = new URL(httpServerUrl);
serverUrl.protocol = serverUrl.protocol === "https:" ? "wss:" : "ws:";
const assetDirectory = await mkdtemp(join(tmpdir(), "brawlback-contract-assets-"));
const testBrawlIso = join(assetDirectory, "brawl.iso");
const testProjectPlusSd = join(assetDirectory, "sd.raw");
const brawlHeader = Buffer.alloc(32);
Buffer.from("RSBE01", "ascii").copy(brawlHeader);
await writeFile(testBrawlIso, brawlHeader);
await writeFile(testProjectPlusSd, Buffer.alloc(32));

const settings = {
  serverUrl: serverUrl.toString().replace(/\/$/, ""), settingsDefaultsVersion: 3,
  saveReplays: true, enableInGameChat: true, disableProjectPlusMusic: false, enableDeepLogging: false,
  enableNetplayReplays: true, enableRandomInputs: false, remoteRamMatch: false,
  startFullscreen: false, aspectRatio: 5,
  videoBackend: process.platform === 'darwin' ? 'Metal' : 'Vulkan',
  internalResolution: 1,
  controllerType: "gamecube", controllerTagProfile: {}, latencyMode: "safe",
  latencyOverrideEnabled: false, latencyOverrideDelay: 1, latencyOverrideRollback: 5,
  maximumMatchPingMs: 300,
  brawlIsoPath: testBrawlIso, projectPlusSdPath: projectPlusSdPath ?? testProjectPlusSd,
  otherGamesPath: "", extraGameFiles: [], setupComplete: true,
};

function eventInbox() {
  const queued = [];
  const waiters = [];
  return {
    receive(event) {
      if (event.type === "error") {
        const error = new Error(`Server rejected production request: ${event.error}`);
        for (const waiter of waiters.splice(0)) waiter.reject(error);
        queued.push(event);
        return;
      }
      const index = waiters.findIndex((waiter) => waiter.type === event.type);
      if (index >= 0) waiters.splice(index, 1)[0].resolve(event);
      else queued.push(event);
    },
    next(type) {
      const errorIndex = queued.findIndex((event) => event.type === "error");
      if (errorIndex >= 0) {
        const [event] = queued.splice(errorIndex, 1);
        return Promise.reject(new Error(`Server rejected production request: ${event.error}`));
      }
      const index = queued.findIndex((event) => event.type === type);
      if (index >= 0) return Promise.resolve(queued.splice(index, 1)[0]);
      return new Promise((resolve, reject) => {
        const waiter = { type, resolve, reject };
        waiters.push(waiter);
        setTimeout(() => {
          const waiterIndex = waiters.indexOf(waiter);
          if (waiterIndex >= 0) waiters.splice(waiterIndex, 1);
          reject(new Error(`Timed out waiting for production event ${type}`));
        }, 10_000).unref();
      });
    },
  };
}

const accounts = await Promise.all(
  Array.from({ length: playerCount }, (_, index) => index + 1)
    .map((seat) => api.createLocalTestSession(settings, seat)),
);

const clients = [];
async function runNativePeerPing(probe, index, directory) {
  const requestPath = join(directory, `ping-p${index + 1}.json`);
  const resultPath = join(directory, `ping-result-p${index + 1}.json`);
  await writeFile(requestPath, JSON.stringify({
    challengeId: probe.candidate_id,
    probeId: probe.ping_probe_id,
    playerId: probe.ping_player_id,
    token: probe.ping_probe_token,
    secret: probe.ping_probe_secret,
    rendezvousAddr: probe.ping_rendezvous_addr,
  }));
  await new Promise((resolve, reject) => {
    const child = spawn(validatorPath, ["--run-peer-ping", requestPath, resultPath], { windowsHide: true });
    let stderr = "";
    child.stderr.on("data", (data) => { stderr += data; });
    child.once("error", reject);
    child.once("exit", (code) => code === 0 ? resolve() : reject(new Error(stderr || `Native peer ping exited with ${code}`)));
  });
  return JSON.parse(await readFile(resultPath, "utf8"));
}

try {
  for (const account of accounts) {
    const inbox = eventInbox();
    const socket = await api.connectSocket(settings, account.token, inbox.receive, () => {});
    await new Promise((resolve, reject) => {
      if (socket.readyState === WebSocket.OPEN) return resolve();
      socket.addEventListener("open", resolve, { once: true });
      socket.addEventListener("error", () => reject(new Error("Production WebSocket connection failed")), { once: true });
    });
    clients.push({ socket, inbox });
  }

  await Promise.all(clients.map(({ inbox }) => inbox.next("hello")));
  const probePromises = clients.map(({ inbox }) => inbox.next("match_probe"));
  const proposals = clients.map((_, index) => matchmaking.buildSessionProposal({
    inputDelayMode: index === 0 ? "normal" : "safe", rollback: { rollback_window_override: 5 },
    frameBoundary: index === 0 ? 1 : 5,
    controllerType: "gamecube",
    controllerTag: {},
  }));
  clients.forEach(({ socket }, index) => socket.send(JSON.stringify(
    // Every simulated peer runs the same game files, so they share one matchmaking hash.
    matchmaking.buildQueueJoinRequest(matchmakingGame, { gameHash: "ab".repeat(32), acceptedGameHashes: [] }, playerCount, proposals[index]),
  )));

  const probes = await Promise.all(probePromises);
  assert.equal(probes[0].candidate_id, probes[1].candidate_id);
  const pingDirectory = await mkdtemp(join(tmpdir(), "brawlback-ping-contract-"));
  try {
    const results = await Promise.all(probes.map((probe, index) => runNativePeerPing(probe, index, pingDirectory)));
    results.forEach((result, index) => assert.equal(
      result.state,
      "complete",
      `Native peer ping P${index + 1} did not complete: ${JSON.stringify(result)}`,
    ));
    results.forEach((result, index) => assert.ok(
      result.pingMs <= settings.maximumMatchPingMs,
      `Native peer ping P${index + 1} exceeded the test limit: ${JSON.stringify(result)}`,
    ));
    results.forEach((result, index) => clients[index].socket.send(JSON.stringify({
      action: "match_probe_result",
      candidate_id: probes[index].candidate_id,
      accepted: result.state === "complete" && result.pingMs <= settings.maximumMatchPingMs,
      ping_ms: result.pingMs,
      jitter_ms: result.jitterMs,
      loss_percent: result.lossPercent,
    })));
  } finally {
    await rm(pingDirectory, { recursive: true, force: true });
  }

  // connectSocket has already run parseServerEvent on both real match_found messages.
  const matchPromises = clients.map(({ inbox }) => inbox.next("match_found"));
  const matches = await Promise.all(matchPromises);
  assert.equal(matches[0].match_id, matches[1].match_id);
  assert.deepEqual(matches.map((match) => match.seat).sort(), Array.from({ length: playerCount }, (_, index) => index + 1));
  for (const match of matches) {
    assert.equal(
      match.players.some((player) => player.player_id === match.player_id && player.seat === match.seat),
      true,
      "Each production ticket must map its player_id to its assigned seat",
    );
  }
  assert.equal(matches[0].frame_boundary, matches[1].frame_boundary);
  assert.deepEqual(matches.map((match) => Object.hasOwn(match, "disable_project_plus_music")), Array(playerCount).fill(false));
  assert.equal([1, 5].includes(matches[0].frame_boundary), true);
  assert.deepEqual(matches.map((match) => match.input_delay_mode), Array(playerCount).fill("safe"));
  assert.deepEqual(matches.map((match) => match.rollback_window_override), Array(playerCount).fill(5));
  assert.deepEqual(matches.map((match) => match.players.map((player) => player.seat)),
    Array.from({ length: playerCount }, () => Array.from({ length: playerCount }, (_, index) => index + 1)));

  const directory = await mkdtemp(join(tmpdir(), "brawlback-contract-"));
  try {
    for (const [index, match] of matches.entries()) {
      const requestPath = join(directory, `launch-p${index + 1}.json`);
      const ticketPath = join(directory, `ticket-p${index + 1}.json`);
      const localSettings = { ...settings, disableProjectPlusMusic: index === 0 };
      const launchRequest = launchContract.buildManagedLaunchRequest(match, localSettings);
      assert.equal(launchRequest.disableProjectPlusMusic, index === 0);
      await writeFile(requestPath, JSON.stringify(launchRequest));
      const validation = spawnSync(validatorPath, ["--validate-brawlback-launch-request", requestPath], {
        encoding: "utf8", windowsHide: true,
      });
      assert.equal(validation.status, 0, validation.stderr || validation.stdout || `P${index + 1} native launch request failed`);
      const ticketBuild = spawnSync(validatorPath, ["--build-brawlback-ticket-from-launch-request", requestPath, ticketPath], {
        encoding: "utf8", windowsHide: true,
      });
      assert.equal(ticketBuild.status, 0, ticketBuild.stderr || ticketBuild.stdout || `P${index + 1} ticket build failed`);
      const dolphinValidation = spawnSync(
        dolphinValidatorPath,
        ["--validate-brawlback-ticket", ticketPath],
        { encoding: "utf8", windowsHide: true },
      );
      assert.equal(
        dolphinValidation.status,
        0,
        dolphinValidation.stderr || dolphinValidation.stdout || `P${index + 1} Dolphin ticket validation failed`,
      );
    }
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
  console.log(`PASS: production auth -> socket parser -> ${playerCount}-player peer ping -> server match -> native launch contract`);
} finally {
  for (const client of clients) client.socket.close();
  await rm(assetDirectory, { recursive: true, force: true });
}
