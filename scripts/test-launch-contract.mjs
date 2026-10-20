import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Buffer } from "node:buffer";
import ts from "typescript";

async function importProductionModule(path) {
  const source = await readFile(new URL(path, import.meta.url), "utf8");
  const compiled = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
    fileName: path,
    reportDiagnostics: true,
  });
  assert.deepEqual(compiled.diagnostics ?? [], [], `${path} must transpile without diagnostics`);
  const moduleUrl = `data:text/javascript;base64,${Buffer.from(compiled.outputText).toString("base64")}`;
  return import(moduleUrl);
}

const [{ parseServerEvent }, matchmaking, launchContract] = await Promise.all([
  importProductionModule("../src/api.ts"),
  importProductionModule("../src/matchmaking-contract.ts"),
  importProductionModule("../src/launch-contract.ts"),
]);

const matchFound = {
  type: "match_found",
  contract_version: 1,
  match_id: "match-fixture",
  player_id: "player-one",
  seat: 1,
  players: [{
    player_id: "player-one",
    display_name: "Player One",
    seat: 1,
    controller_type: "gamecube",
    controller_tag: "P1",
    controller_profile: "001122",
  }],
  rendezvous_addr: "match.example.invalid:9000",
  rendezvous_token: "fixture-token",
  expires_at: "2026-10-19T12:00:00Z",
  test_solo: true,
  game: "project-plus",
  input_delay_mode: "safe",
  frame_boundary: 1,
};

assert.equal(parseServerEvent(matchFound).frame_boundary, 1);
assert.throws(
  () => parseServerEvent({ ...matchFound, frame_boundary: undefined }),
  /invalid match_found contract: frame_boundary/,
);

const matchProbe = {
  type: "match_probe",
  candidate_id: "candidate-fixture",
  ping_probe_id: "probe-fixture",
  ping_probe_token: "token-fixture",
  ping_probe_secret: "secret-fixture",
  ping_rendezvous_addr: "match.example.invalid:9000",
  ping_player_id: "player-one",
  expires_at: "2026-10-19T12:00:00Z",
};
assert.equal(parseServerEvent(matchProbe).candidate_id, "candidate-fixture");
assert.throws(
  () => parseServerEvent({ ...matchProbe, ping_probe_token: "" }),
  /invalid match_probe contract: ping_probe_token/,
);
assert.throws(
  () => parseServerEvent({ ...matchFound, contract_version: 2 }),
  /invalid match_found contract/,
);

const proposal = matchmaking.buildSessionProposal({
  inputDelayMode: "safe",
  rollback: { rollback_window_override: 5 },
  frameBoundary: 4,
  controllerType: "gamecube",
  controllerTag: { controller_tag: "P1", controller_profile: "001122" },
});
assert.deepEqual(matchmaking.buildQueueJoinRequest("project-plus", 2, proposal), {
  action: "queue_join",
  game: "project-plus",
  mode: "unranked",
  players: 2,
  input_delay_mode: "safe",
  rollback_window_override: 5,
  frame_boundary: 4,
  controller_type: "gamecube",
  controller_tag: "P1",
  controller_profile: "001122",
});

const settings = {
  saveReplays: true,
  disableProjectPlusMusic: false,
  enableDeepLogging: false,
  enableNetplayReplays: true,
  enableRandomInputs: false,
  remoteRamMatch: false,
  startFullscreen: false,
  aspectRatio: 5,
  videoBackend: "D3D",
  internalResolution: 1,
  latencyOverrideEnabled: false,
  latencyOverrideDelay: 1,
  brawlIsoPath: "fixture.iso",
  projectPlusSdPath: "fixture.raw",
};
const launchRequest = launchContract.buildManagedLaunchRequest(matchFound, settings);
assert.equal(launchRequest.assignment.frame_boundary, 1);
assert.equal(launchRequest.assignment.contract_version, 1);
assert.equal(Object.hasOwn(launchRequest, "frame_boundary"), false);

console.log("Launch contract tests passed.");
