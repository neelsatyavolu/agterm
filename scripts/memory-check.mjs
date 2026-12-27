// Exercise the packaged servers in a disposable repo store, without a running app.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const store = mkdtempSync(join(tmpdir(), "agterm-memory-"));
const env = {
  PATH: process.env.PATH, AGTERM_AGENT_TOOLS: "0", AGMUX_PROJECT_ID: "test", AGMUX_SESSION_ID: "tab",
  AGMUX_MEMORY_STORE: join(store, "memory.json"), AGMUX_HANDOFF_STORE: join(store, "handoffs.json"),
  AGMUX_MEMORY_MD: join(store, "MEMORY.md"), AGMUX_SESSIONS_MD: join(store, "SESSIONS.md"),
};
function run(file, calls) {
  const requests = [
    { method: "initialize", params: { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "check", version: "1" } } },
    { method: "notifications/initialized" }, { method: "tools/list" },
    ...calls.map(name => ({ method: "tools/call", params: { name, arguments: {} } })),
  ];
  const input = requests.map((request, id) => JSON.stringify({ jsonrpc: "2.0", id: id === 1 ? undefined : id, ...request })).join("\n") + "\n";
  const path = fileURLToPath(new URL("../Resources/mcp/" + file, import.meta.url));
  const child = spawnSync(process.execPath, [path, "agterm-app"], { env, input, encoding: "utf8", timeout: 10000 });
  assert.equal(child.status, 0, child.stderr);
  return Object.fromEntries(child.stdout.trim().split("\n").map(JSON.parse).map(({id, result}) => [id, result]));
}
try {
  const old = run("retired-memory.mjs", ["memory_add", "session_upsert", "search"]);
  assert.deepEqual(old[2].tools, []);
  for (const [index, name] of ["memory_add", "handoff_write", "memory_search"].entries()) {
    assert.equal(old[index + 3].isError, true);
    assert.ok(old[index + 3].content[0].text.includes("agterm-app." + name));
  }
  assert.ok(!existsSync(env.AGMUX_MEMORY_STORE) && !existsSync(env.AGMUX_HANDOFF_STORE));
  const current = run("agterm-mcp.bundle.mjs", ["memory_health"]);
  for (const name of ["memory_add", "memory_list", "memory_health", "memory_get", "memory_search", "memory_update",
    "memory_set_state", "memory_supersede", "handoff_list", "handoff_get", "handoff_write", "handoff_excerpt"]) {
    assert.ok(current[2].tools.some(tool => tool.name === name), name);
  }
  assert.ok(!current[3].isError);
  console.log("Legacy calls rejected. Memory and handoff tools available in agterm.");
} finally {
  rmSync(store, { recursive: true, force: true });
}
