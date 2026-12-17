import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import test from "node:test";
import { parseEnv } from "node:util";

function registrySettings(githubActions) {
  const output = execFileSync(
    process.execPath,
    ["scripts/native-registries.mjs"],
    {
      encoding: "utf8",
      env: {
        ...process.env,
        GITHUB_ACTIONS: githubActions,
        CARGO_REGISTRIES_ORBIT_INDEX: "sparse+https://example.invalid/",
        NPM_CONFIG_REGISTRY: "https://example.invalid/",
      },
    },
  );
  return parseEnv(output);
}

test("GitHub Actions selects official registries before installing tools", () => {
  assert.deepEqual(registrySettings("true"), {
    CARGO_REGISTRIES_ORBIT_INDEX: "sparse+https://index.crates.io/",
    NPM_CONFIG_REGISTRY: "https://registry.npmjs.org/",
  });
});

test("local builds keep the project Cargo index and npm mirror", () => {
  assert.deepEqual(registrySettings("false"), {
    NPM_CONFIG_REGISTRY: "https://registry.npmmirror.com/",
  });
});
