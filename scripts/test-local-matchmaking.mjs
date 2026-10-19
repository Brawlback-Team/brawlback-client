import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import ts from "typescript";

const httpServerUrl = process.argv[2];
const validatorPath = process.argv[3];
const matchmakingGame = process.argv[4] ?? "project-plus";
assert.ok(httpServerUrl, "Usage: test-local-matchmaking.mjs <http-server-url> <client-validator-path>");
assert.ok(validatorPath, "A built Brawlback client executable is required");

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
const settings = {
  serverUrl: serverUrl.toString().replace(/\/$/, ""), settingsDefaultsVersion: 3,
  saveReplays: true, disableProjectPlusMusic: false, enableDeepLogging: false,
  enableNetplayReplays: true, enableRandomInputs: false, remoteRamMatch: false,
  startFullscreen: false, aspectRatio: 5, videoBackend: "D3D", internalResolution: 1,
  controllerType: "gamecube", controllerTagProfile: {}, latencyMode: "safe",
  latencyOverrideEnabled: false, latencyOverrideDelay: 1, latencyOverrideRollback: 5,
  brawlIsoPath: "fixtures/brawl.iso", projectPlusSdPath: "fixtures/sd.raw",
  otherGamesPath: "", setupComplete: true,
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

const unique = `${Date.now().toString(36)}${process.pid.toString(36)}`;
const accounts = await Promise.all([1, 2].map((seat) => api.authenticate(settings, "register", {
  username: `contract_${seat}_${unique}`,
  display_name: `Contract ${seat}`,
  email: "",
  password: "contract-password-123",
})));

const clients = [];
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
  const matchPromises = clients.map(({ inbox }) => inbox.next("match_found"));
  const proposals = [
    matchmaking.buildSessionProposal({
      inputDelayMode: "normal", rollback: { rollback_window_override: 5 }, frameBoundary: 1,
      controllerType: "gamecube", controllerTag: {},
    }),
    matchmaking.buildSessionProposal({
      inputDelayMode: "safe", rollback: { rollback_window_override: 5 }, frameBoundary: 5,
      controllerType: "gamecube", controllerTag: {},
    }),
  ];
  clients.forEach(({ socket }, index) => socket.send(JSON.stringify(
    matchmaking.buildQueueJoinRequest(matchmakingGame, 2, proposals[index]),
  )));

  // connectSocket has already run parseServerEvent on both real match_found messages.
  const matches = await Promise.all(matchPromises);
  assert.equal(matches[0].match_id, matches[1].match_id);
  assert.deepEqual(matches.map((match) => match.seat).sort(), [1, 2]);
  for (const match of matches) {
    assert.equal(
      match.players.some((player) => player.player_id === match.player_id && player.seat === match.seat),
      true,
      "Each production ticket must map its player_id to its assigned seat",
    );
  }
  assert.equal(matches[0].frame_boundary, matches[1].frame_boundary);
  assert.equal([1, 5].includes(matches[0].frame_boundary), true);
  assert.deepEqual(matches.map((match) => match.input_delay_mode), ["safe", "safe"]);
  assert.deepEqual(matches.map((match) => match.rollback_window_override), [5, 5]);
  assert.deepEqual(matches.map((match) => match.players.map((player) => player.seat)), [[1, 2], [1, 2]]);

  const directory = await mkdtemp(join(tmpdir(), "brawlback-contract-"));
  try {
    for (const [index, match] of matches.entries()) {
      const requestPath = join(directory, `launch-p${index + 1}.json`);
      await writeFile(requestPath, JSON.stringify(launchContract.buildManagedLaunchRequest(match, settings)));
      const validation = spawnSync(validatorPath, ["--validate-brawlback-launch-request", requestPath], {
        encoding: "utf8", windowsHide: true,
      });
      assert.equal(validation.status, 0, validation.stderr || validation.stdout || `P${index + 1} native launch request failed`);
    }
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
  console.log("PASS: production auth -> socket parser -> queue contract -> server match -> native launch contract (P1 and P2)");
} finally {
  for (const client of clients) client.socket.close();
}
