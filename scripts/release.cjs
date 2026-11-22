const { readFileSync } = require("node:fs");
const path = require("node:path");
const { setTimeout: delay } = require("node:timers/promises");

const artifactNames = ["brawlback-windows", "brawlback-linux", "brawlback-macos"];

function readVersions() {
  const root = path.resolve(__dirname, "..");
  const read = (file) => readFileSync(path.join(root, file), "utf8");
  const lock = JSON.parse(read("package-lock.json"));
  const cargoPackage = read("src-tauri/Cargo.toml").split(/^\[/m)
    .find((section) => section.startsWith("package]"));
  const cargoLockPackage = read("src-tauri/Cargo.lock").split("[[package]]")
    .find((section) => /^name = "brawlback-client"$/m.test(section));
  const version = (section) => section?.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
  return {
    "package.json": JSON.parse(read("package.json")).version,
    "package-lock.json": lock.version,
    "package-lock.json packages[root]": lock.packages[""].version,
    "src-tauri/tauri.conf.json": JSON.parse(read("src-tauri/tauri.conf.json")).version,
    "src-tauri/Cargo.toml": version(cargoPackage),
    "src-tauri/Cargo.lock": version(cargoLockPackage),
  };
}

function validateVersions(versions, tag) {
  const expected = versions["package.json"];
  if (!expected) throw new Error("package.json has no version");
  for (const [file, version] of Object.entries(versions)) {
    if (version !== expected) {
      throw new Error(`${file} has version ${version}; expected ${expected}. Update all version files before building.`);
    }
  }
  if (tag !== undefined) {
    if (!/^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(tag)) {
      throw new Error("Stable launcher releases require a vMAJOR.MINOR.PATCH tag (for example v0.1.37).");
    }
    if (tag !== `v${expected}`) {
      throw new Error(`Tag ${tag} does not match application version ${expected}. Tag the commit containing that version.`);
    }
  }
  return expected;
}

async function waitForBuild({ github, context, core }, { sleep = delay, attempts = 120 } = {}) {
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    const { data } = await github.rest.actions.listWorkflowRuns({
      ...context.repo,
      workflow_id: "ci.yml",
      head_sha: context.sha,
      branch: "master",
      event: "push",
      per_page: 100,
    });
    const run = data.workflow_runs
      .filter((candidate) => candidate.head_sha === context.sha
        && candidate.head_branch === "master" && candidate.event === "push")
      .sort((a, b) => b.run_number - a.run_number)[0];

    if (run?.status === "completed") {
      if (run.conclusion !== "success") {
        throw new Error(`Build ${run.id} for ${context.sha} ended with ${run.conclusion}. Rerun the build, then rerun this release workflow.`);
      }
      const artifacts = await github.paginate(github.rest.actions.listWorkflowRunArtifacts, {
        ...context.repo,
        run_id: run.id,
        per_page: 100,
      });
      const selected = artifactNames.map((name) => {
        const artifact = artifacts.find((candidate) => candidate.name === name);
        if (!artifact || artifact.expired || artifact.size_in_bytes <= 0) {
          throw new Error(`Build ${run.id} has no usable ${name} artifact. Rerun all build jobs, then rerun this release workflow.`);
        }
        return artifact.id;
      });
      core.info(`Using all platform installers from successful build ${run.id} (${context.sha}).`);
      return { runId: run.id, artifactIds: selected };
    }

    core.info(run
      ? `Waiting for build ${run.id} (${run.status}) for ${context.sha}.`
      : `Waiting for a master push build of ${context.sha}.`);
    if (attempt + 1 < attempts) await sleep(30_000);
  }
  throw new Error(`Timed out waiting for a successful build of ${context.sha}. Push that commit to master and rerun this release workflow after its build succeeds.`);
}

module.exports = { readVersions, validateVersions, waitForBuild };

if (require.main === module) {
  try {
    const version = validateVersions(readVersions(), process.argv[2]);
    console.log(`Release version verified: ${version}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
