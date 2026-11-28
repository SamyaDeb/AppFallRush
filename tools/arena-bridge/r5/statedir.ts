// R5: the bridge's and the gateway's state directories of one run (the first gate run reused one shared bridge data dir
// across runs; a fresh one per run keeps earlier runs' matches out of this run's WAL). The same paths for the whole run,
// so the harness's own kills / restarts resume from them; other runs' directories are never touched.
import { basename, join } from "node:path";

export function runStateDirs(state: string, runDir: string, override?: string) {
  const label = basename(runDir.replace(/\/+$/, ""));
  if (!label || label === "." || label === "..") throw new Error("runStateDirs: a run directory with a name is required");
  const root = override || join(state, "runs", label);
  return { root, bridgeData: join(root, "bridge-data"), gatewayState: join(root, "gw-state") };
}
