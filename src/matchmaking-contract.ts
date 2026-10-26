import type { GameHashes } from "./app-model";
import type { ControllerType, FrameBoundary, LatencyMode } from "./types";

export interface SessionProposal {
  input_delay_mode: LatencyMode;
  rollback_window_override?: number;
  frame_boundary: FrameBoundary;
  disable_project_plus_music: boolean;
  controller_type: ControllerType;
  controller_tag?: string;
  controller_profile?: string;
}

export function buildSessionProposal(input: {
  inputDelayMode: LatencyMode;
  rollback: { rollback_window_override?: number };
  frameBoundary: FrameBoundary;
  disableProjectPlusMusic: boolean;
  controllerType: ControllerType;
  controllerTag: { controller_tag?: string; controller_profile?: string };
}): SessionProposal {
  return {
    input_delay_mode: input.inputDelayMode,
    ...input.rollback,
    frame_boundary: input.frameBoundary,
    disable_project_plus_music: input.disableProjectPlusMusic,
    controller_type: input.controllerType,
    ...input.controllerTag,
  };
}

export function buildQueueJoinRequest(
  game: string,
  hashes: GameHashes,
  players: 2 | 4,
  proposal: SessionProposal,
) {
  return {
    action: "queue_join" as const,
    game,
    game_hash: hashes.gameHash,
    accepted_game_hashes: hashes.acceptedGameHashes,
    mode: "unranked" as const,
    players,
    ...proposal,
  };
}
