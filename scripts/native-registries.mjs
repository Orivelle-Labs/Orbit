// The action and the sanitized native build environment must use the same sources.
export const nativeRegistries =
  process.env.GITHUB_ACTIONS === "true"
    ? {
        CARGO_REGISTRIES_ORBIT_INDEX: "sparse+https://index.crates.io/",
        NPM_CONFIG_REGISTRY: "https://registry.npmjs.org/",
      }
    : { NPM_CONFIG_REGISTRY: "https://registry.npmmirror.com/" };

if (import.meta.main) {
  for (const [key, value] of Object.entries(nativeRegistries)) {
    console.log(`${key}=${value}`);
  }
}
