// Shadows an existing agmux-memory registration for this launch only. No store access.
import { createInterface } from "node:readline";

const server = process.argv[2] === "agterm-app" ? "agterm-app" : "agterm";
const instructions = `agmux-memory is retired in agterm tabs. Use ${server} for project memory and handoffs when enabled in this repository.`;
const replacements = new Map(Object.entries({
  search: "memory_search", session_upsert: "handoff_write", session_list: "handoff_list",
  session_get: "handoff_get", session_excerpt: "handoff_excerpt",
  memory_archive: "memory_set_state", memory_restore: "memory_set_state",
  memory_resolve: "memory_set_state", memory_reopen: "memory_set_state",
}));

for await (const line of createInterface({ input: process.stdin })) {
  let request;
  try { request = JSON.parse(line); } catch { continue; }
  if (request?.id == null) continue;
  const { id, method, params } = request;
  let result;
  switch (method) {
    case "initialize":
      result = { protocolVersion: params?.protocolVersion, capabilities: { tools: {} },
        serverInfo: { name: "agmux-memory", version: "1.0.0" }, instructions };
      break;
    case "ping": result = {}; break;
    case "tools/list": result = { tools: [] }; break;
    case "tools/call": {
      const next = replacements.get(params?.name) ?? params?.name;
      const hint = typeof next === "string" && /^(memory|handoff)_\w+$/.test(next) ? ` Use ${server}.${next}.` : "";
      result = { isError: true, content: [{ type: "text", text: instructions + hint }] };
      break;
    }
    default:
      console.log(JSON.stringify({ jsonrpc: "2.0", id, error: { code: -32601, message: instructions } }));
      continue;
  }
  console.log(JSON.stringify({ jsonrpc: "2.0", id, result }));
}
