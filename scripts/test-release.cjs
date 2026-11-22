const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readVersions, validateVersions, waitForBuild } = require("./release.cjs");

const sha = "a".repeat(40);
const successfulRun = {
  id: 42, run_number: 7, head_sha: sha, head_branch: "master",
  event: "push", status: "completed", conclusion: "success",
};
const installers = ["windows", "linux", "macos"].map((platform, index) => ({
  id: index + 10, name: `brawlback-${platform}`, expired: false, size_in_bytes: 1024,
}));

function fixture(responses, artifacts = installers) {
  const requests = [];
  let polls = 0;
  return {
    requests,
    args: {
      context: { repo: { owner: "example", repo: "client" }, sha },
      core: { info() {} },
      github: {
        rest: { actions: {
          async listWorkflowRuns(request) {
            requests.push(request);
            return { data: { workflow_runs: responses[Math.min(polls++, responses.length - 1)] } };
          },
          listWorkflowRunArtifacts() {},
        } },
        async paginate(_method, request) {
          assert.equal(request.run_id, 42);
          return artifacts;
        },
      },
    },
    options: { sleep: async () => {}, attempts: 3 },
  };
}

test("the checked-in version files agree", () => {
  const versions = readVersions();
  assert.equal(validateVersions(versions, `v${versions["package.json"]}`), versions["package.json"]);
});

test("release tags cannot publish a different version or a prerelease", () => {
  const versions = { "package.json": "1.2.3", "src-tauri/Cargo.toml": "1.2.3" };
  for (const tag of ["v1.2.4", "v1.2.3-beta.1", "nightly", "1.2.3", "v01.2.3"]) {
    assert.throws(() => validateVersions(versions, tag));
  }
  assert.throws(() => validateVersions({ ...versions, "src-tauri/Cargo.toml": "1.2.2" }), /expected 1.2.3/);
});

test("a release waits for the exact commit and downloads all its platform artifacts", async () => {
  const f = fixture([[], [{ ...successfulRun, status: "in_progress", conclusion: null }], [successfulRun]]);
  assert.deepEqual(await waitForBuild(f.args, f.options), { runId: 42, artifactIds: [10, 11, 12] });
  assert.equal(f.requests.length, 3);
  for (const request of f.requests) {
    assert.equal(request.head_sha, sha);
    assert.equal(request.workflow_id, "ci.yml");
    assert.equal(request.event, "push");
    assert.equal(request.branch, "master");
  }
});

test("newer commits, PR builds, and other branches cannot supply release artifacts", async () => {
  const f = fixture([[
    { ...successfulRun, id: 43, run_number: 8, head_sha: "b".repeat(40) },
    { ...successfulRun, id: 44, run_number: 9, event: "pull_request" },
    { ...successfulRun, id: 45, run_number: 10, head_branch: "feature" },
  ]]);
  await assert.rejects(waitForBuild(f.args, f.options), /Timed out/);
});

test("failed or cancelled builds never publish, even if an older build succeeded", async () => {
  for (const conclusion of ["failure", "cancelled", "timed_out"]) {
    const f = fixture([[successfulRun, { ...successfulRun, id: 43, run_number: 8, conclusion }]]);
    await assert.rejects(waitForBuild(f.args, f.options), new RegExp(`ended with ${conclusion}`));
  }
});

test("missing, expired, or empty platform artifacts stop publication", async () => {
  for (const artifacts of [
    installers.slice(0, 2),
    installers.map((artifact) => ({ ...artifact, expired: true })),
    installers.map((artifact) => ({ ...artifact, size_in_bytes: 0 })),
  ]) {
    const f = fixture([[successfulRun]], artifacts);
    await assert.rejects(waitForBuild(f.args, f.options), /no usable brawlback-/);
  }
});
