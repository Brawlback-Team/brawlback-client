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

const [{ parseServerEvent }, matchmaking, launchContract, appModel] = await Promise.all([
  importProductionModule("../src/api.ts"),
  importProductionModule("../src/matchmaking-contract.ts"),
  importProductionModule("../src/launch-contract.ts"),
  importProductionModule("../src/app-model.ts"),
]);

assert.equal(appModel.defaultSettings.videoBackend, "Vulkan");
assert.equal(appModel.defaultLobbyName("Nyx The Shield"), "Nyx The Shield's Lobby");
assert.equal(appModel.defaultLobbyName("A".repeat(40)).length, 32);
assert.equal(appModel.internalResolutionLabel(1), "Native (640x528)");
assert.equal(appModel.internalResolutionLabel(2), "2× Native (1280x1056) for 720p");
assert.equal(appModel.internalResolutionLabel(3), "3× Native (1920x1584) for 1080p");
assert.equal(appModel.dolphinSettingLockReason("internalResolution", { configureOpen: false, gameRunning: false }), "");
assert.equal(appModel.dolphinSettingLockReason("internalResolution", { configureOpen: false, gameRunning: true }), "");
assert.equal(appModel.dolphinSettingLockReason("internalResolution", { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
assert.equal(appModel.dolphinSettingLockReason("startFullscreen", { configureOpen: false, gameRunning: false }), "");
assert.equal(appModel.dolphinSettingLockReason("startFullscreen", { configureOpen: false, gameRunning: true }), "Can't be changed during a game");
assert.equal(appModel.dolphinSettingLockReason("videoBackend", { configureOpen: false, gameRunning: false }), "");
assert.equal(appModel.dolphinSettingLockReason("videoBackend", { configureOpen: false, gameRunning: true }), "Can't be changed during a game");
assert.equal(appModel.dolphinSettingLockReason("videoBackend", { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
assert.equal(appModel.dolphinSettingLockReason("aspectRatio", { configureOpen: false, gameRunning: true }), "");
assert.equal(appModel.dolphinSettingLockReason("aspectRatio", { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
assert.equal(appModel.dolphinSettingLockReason("shaderCompilationMode", { configureOpen: false, gameRunning: true }), "");
assert.equal(appModel.dolphinSettingLockReason("shaderCompilationMode", { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
for (const setting of ["controllerType", "controllerTagProfile"]) {
  assert.equal(appModel.dolphinSettingLockReason(setting, { configureOpen: false, gameRunning: false }), "");
  assert.equal(appModel.dolphinSettingLockReason(setting, { configureOpen: false, gameRunning: true }), "Can't be changed during a game");
  assert.equal(appModel.dolphinSettingLockReason(setting, { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
}
for (const setting of ["antiAliasing", "textureFiltering", "postProcessingShader", "showFps", "showFrameTimes", "showNetplayPing", "showNetplayChat"]) {
  assert.equal(appModel.dolphinSettingLockReason(setting, { configureOpen: false, gameRunning: true }), "");
  assert.equal(appModel.dolphinSettingLockReason(setting, { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
}
// Volume is the one setting Configure Dolphin also applies, and the audio backend only applies at startup.
assert.equal(appModel.dolphinSettingLockReason("volume", { configureOpen: true, gameRunning: false }), "");
assert.equal(appModel.dolphinSettingLockReason("volume", { configureOpen: false, gameRunning: true }), "");
assert.equal(appModel.dolphinSettingLockReason("audioBackend", { configureOpen: false, gameRunning: true }), "Can't be changed during a game");
assert.equal(appModel.dolphinSettingLockReason("audioBackend", { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
{
  const customized = { ...appModel.defaultSettings, brawlIsoPath: "C:/Brawl.iso", extraGameFiles: ["C:/Other.iso"], setupComplete: true, dolphinGraphicsSynced: true, volume: 80, showFps: false, saveReplays: false };
  const reset = appModel.resetSettings(customized);
  assert.equal(reset.brawlIsoPath, "C:/Brawl.iso");
  assert.deepEqual(reset.extraGameFiles, ["C:/Other.iso"]);
  assert.equal(reset.setupComplete, true);
  assert.equal(reset.dolphinGraphicsSynced, true);
  assert.equal(reset.volume, appModel.defaultSettings.volume);
  assert.equal(reset.showFps, appModel.defaultSettings.showFps);
  assert.equal(reset.saveReplays, appModel.defaultSettings.saveReplays);
}
assert.equal(appModel.antiAliasingChoice({ samples: 1, supersampling: true }), 0);
assert.equal(appModel.antiAliasingChoice({ samples: 4, supersampling: true }), 5);
assert.equal(appModel.antiAliasingChoice({ samples: 16, supersampling: false }), -1);
assert.equal(appModel.textureFilteringChoice({ mode: 0, anisotropy: -1 }), 0);
assert.equal(appModel.textureFilteringChoice({ mode: 2, anisotropy: 4 }), 11);
assert.equal(appModel.textureFilteringChoice({ mode: 1, anisotropy: 2 }), -1);
assert.equal(appModel.dolphinSettingLockReason("waitForShadersBeforeStarting", { configureOpen: false, gameRunning: false }), "");
assert.equal(appModel.dolphinSettingLockReason("loadCustomTextures", { configureOpen: false, gameRunning: false }), "");
assert.equal(appModel.dolphinSettingLockReason("loadCustomTextures", { configureOpen: false, gameRunning: true }), "Can't be changed during a game");
assert.equal(appModel.dolphinSettingLockReason("loadCustomTextures", { configureOpen: true, gameRunning: false }), "Close Dolphin to change this here");
assert.equal(appModel.dolphinSettingLockReason("waitForShadersBeforeStarting", { configureOpen: false, gameRunning: true }), "Can't be changed during a game");
assert.equal(appModel.dolphinSettingLockReason("saveReplays", { configureOpen: false, gameRunning: true }), "Can't be changed during a game");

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
  disable_project_plus_music: true,
};

assert.equal(parseServerEvent(matchFound).frame_boundary, 1);
assert.equal(parseServerEvent(matchFound).disable_project_plus_music, true);
assert.throws(
  () => parseServerEvent({ ...matchFound, frame_boundary: undefined }),
  /invalid match_found contract: frame_boundary/,
);
assert.throws(
  () => parseServerEvent({ ...matchFound, disable_project_plus_music: undefined }),
  /invalid match_found contract: disable_project_plus_music/,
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
  disableProjectPlusMusic: true,
  controllerType: "gamecube",
  controllerTag: { controller_tag: "P1", controller_profile: "001122" },
});
assert.deepEqual(matchmaking.buildQueueJoinRequest("project-plus", { gameHash: "ab".repeat(32), acceptedGameHashes: ["cd".repeat(32)] }, 2, proposal), {
  action: "queue_join",
  game: "project-plus",
  game_hash: "ab".repeat(32),
  accepted_game_hashes: ["cd".repeat(32)],
  mode: "unranked",
  players: 2,
  input_delay_mode: "safe",
  rollback_window_override: 5,
  frame_boundary: 4,
  disable_project_plus_music: true,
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
assert.equal(launchRequest.assignment.disable_project_plus_music, true);
assert.equal(Object.hasOwn(launchRequest, "disableProjectPlusMusic"), false);
assert.equal(Object.hasOwn(launchRequest, "frame_boundary"), false);
assert.equal(launchRequest.baseDiscPath, "fixture.iso");
assert.equal(launchContract.buildManagedLaunchRequest(matchFound, settings, { baseDiscPath: "other.iso" }).baseDiscPath, "other.iso");

const brawlDiscs = ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"];
const dolphinGame = (gameId, path, name = gameId, revision = 0) => ({
  name, path, gameId, revision, discNumber: 0, platform: 1, region: 1, country: 1, regionName: "USA", bannerDataUrl: `banner:${gameId}`,
});
const catalog = {
  bundledLauncherDirectory: "C:\\Brawlback\\Dolphin\\User\\Launcher",
  bundledLaunchers: ["Project+ Netplay Launcher.dol"],
  configs: [
    { folder: "project-plus", source: "bundled", category: "brawl_mod", key: "project-plus", error: null, manifest: {
      schema_version: 2, type: "brawl_mod", name: "Project+", key: "project-plus", game_id: "ID-Project+ Netplay Launcher", revision: 0,
      launcher: { bundled: "Project+ Netplay Launcher.dol" }, base_disc: brawlDiscs, sd_card: { user_file: "project_plus_sd" }, controller_tags: true,
    } },
    { folder: "broken-mod", source: "user", category: "brawl_mod", key: "broken", error: "mod.dol is not a file", manifest: {
      schema_version: 2, type: "brawl_mod", name: "Broken Mod", key: "broken", game_id: "ID-mod", revision: 0, launcher: { path: "mod.dol" },
    } },
    { folder: "melee", source: "user", category: "game", key: null, error: null, manifest: { schema_version: 2, type: "game", name: "Melee Netplay", game_id: "GALE01", revision: 2 } },
    // A configured base disc is a game in its own right: vanilla Brawl as a Brawl mod.
    { folder: "vanilla", source: "user", category: "brawl_mod", key: null, error: null, manifest: { schema_version: 2, type: "brawl_mod", name: "Vanilla Brawl", game_id: "RSBE01", revision: 0 } },
  ],
};
const gameList = [
  dolphinGame("RSBE01", "D:/Games/Brawl.iso", "Super Smash Bros. Brawl"),
  dolphinGame("RSBP01", "C:/Games/Brawl PAL.iso", "Super Smash Bros. Brawl"),
  dolphinGame("ID-Project+ Netplay Launcher", "C:/Brawlback/Dolphin/User/Launcher/Project+ Netplay Launcher.dol"),
  dolphinGame("ID-Project+ Offline Launcher", "c:/brawlback/dolphin/user/launcher/Project+ Offline Launcher.dol"),
  dolphinGame("GALE01", "D:/Games/Melee.iso", "Super Smash Bros. Melee", 2),
  dolphinGame("RNEPDA", "D:/Games/Naruto.iso", "Naruto"),
];
assert.equal(appModel.launcherGameId("Project+ Netplay Launcher.dol"), "ID-Project+ Netplay Launcher");
assert.equal(appModel.gameIdFromQuery(" gale01 "), "GALE01");
assert.equal(appModel.gameIdFromQuery("WSBE"), "WSBE");
assert.equal(appModel.gameIdFromQuery("smash bros"), undefined);
assert.equal(appModel.gameIdFromQuery("TOOLONG1"), undefined);
const definitions = appModel.buildGameDefinitions(catalog, gameList);
// Brawl mods first, then games; the unconfigured PAL Brawl ISO stays hidden as a base disc.
assert.deepEqual(definitions.map((definition) => [definition.category, definition.name]), [
  ["brawl_mod", "Broken Mod"],
  ["brawl_mod", "Project+"],
  ["brawl_mod", "Vanilla Brawl"],
  ["game", "Melee Netplay"],
  ["game", "Naruto · RNEPDA · USA · Rev 0"],
]);
assert.equal(definitions[2].id, appModel.dolphinGameKey(gameList[0]));
const projectPlus = definitions[1];
assert.equal(projectPlus.bannerDataUrl, "banner:ID-Project+ Netplay Launcher");
assert.equal(projectPlus.requiresProjectPlusSd, true);
assert.equal(projectPlus.controllerTags, true);

assert.equal(appModel.resolveBaseDisc(brawlDiscs, gameList, ""), "C:/Games/Brawl PAL.iso");
assert.equal(appModel.resolveBaseDisc(brawlDiscs, gameList, "d:\\games\\brawl.iso"), "D:/Games/Brawl.iso");
assert.equal(appModel.resolveBaseDisc(brawlDiscs, [], "E:\\Brawl.iso"), "E:\\Brawl.iso");
assert.equal(appModel.resolveBaseDisc(["GALE01"], [], "E:\\Brawl.iso"), undefined);
// Project+ only boots the NTSC-U disc. A PAL setup ISO the game list has identified does not qualify,
// but stands in while the game list has not reported it yet.
const palOnly = gameList.filter((game) => game.gameId !== "RSBE01");
assert.equal(appModel.resolveBaseDisc(["RSBE01"], gameList, "C:/Games/Brawl PAL.iso"), "D:/Games/Brawl.iso");
assert.equal(appModel.resolveBaseDisc(["RSBE01"], palOnly, "C:\\Games\\Brawl PAL.iso"), undefined);
assert.equal(appModel.resolveBaseDisc(["RSBE01"], [], "C:\\Games\\Brawl PAL.iso"), "C:\\Games\\Brawl PAL.iso");

const ready = { ...appModel.defaultSettings, brawlIsoPath: "E:\\Brawl.iso", projectPlusSdPath: "sd.raw" };
assert.deepEqual(appModel.gameAvailability(projectPlus, ready, gameList), { available: true });
const missingSd = appModel.gameAvailability(projectPlus, { ...ready, projectPlusSdPath: "" }, gameList);
assert.equal(missingSd.available, false);
assert.equal(missingSd.needsSetup, true);
const missingDisc = appModel.gameAvailability(projectPlus, { ...ready, brawlIsoPath: "" }, []);
assert.match(missingDisc.reason, /RSBE01/);
assert.match(appModel.gameAvailability(definitions[0], ready, gameList).reason, /invalid game config: mod\.dol/);
assert.equal(appModel.gameAvailability(undefined, ready, gameList).available, false);
assert.deepEqual(appModel.controllerTagSessionFields(ready, false), { controller_tag: "", controller_profile: "" });

// Known-good discs: pasted MD5s are split, lowercased, deduplicated, and capped like the server.
const hashA = "d18726e6dfdc8bdbdad540b561051087";
const hashB = "52ce7160ced2505ad5e397477d0ea4fe";
assert.equal(appModel.isDiscHash(hashA), true);
assert.equal(appModel.isDiscHash(hashA.toUpperCase()), false);
assert.equal(appModel.isDiscHash("ab".repeat(32)), false);
assert.deepEqual(appModel.addKnownGoodHashes([hashA], ` ${hashB.toUpperCase()},
${hashA} `), [hashA, hashB]);
assert.throws(() => appModel.addKnownGoodHashes([], "NOT-a-hash"), /NOT-a-hash is not a disc hash/);
const fullList = Array.from({ length: appModel.MAX_KNOWN_GOOD_HASHES }, (_, index) => index.toString(16).padStart(32, "0"));
assert.throws(() => appModel.addKnownGoodHashes(fullList, hashA), /at most 32/);

// A config's known-good discs describe a launcher's base disc or a game config's own disc.
assert.equal(appModel.configDiscPath(catalog.configs[0].manifest, gameList, ""), appModel.resolveBaseDisc(brawlDiscs, gameList, ""));
assert.equal(appModel.configDiscPath(catalog.configs[1].manifest, gameList, ""), undefined);
assert.equal(appModel.configDiscPath(catalog.configs[2].manifest, gameList, ""), "D:/Games/Melee.iso");
assert.equal(appModel.configDiscPath(catalog.configs[2].manifest, [], ""), undefined);

console.log("Launch contract tests passed.");
