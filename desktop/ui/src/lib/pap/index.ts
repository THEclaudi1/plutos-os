// PAP's web provider: Plutos's web apps publish their DOM and ARIA as a live
// tree of named nodes (snapshot, then diffs) for the agent to read and act
// on by name. types.ts is the page <-> host JSON contract.
export { startProvider, VIEWPORT_ROWS, type Provider, type ProviderOptions } from "./observe";
export * from "./types";
