// Run the installed Pi CLI against a loopback model. No credentials or live sessions.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const dir = mkdtempSync(join(tmpdir(), "pi-check-"));
const mcp = fileURLToPath(new URL("../Resources/mcp/", import.meta.url));
const requests = [];
const server = createServer(async (request, response) => {
  let body = "";
  for await (const part of request) body += part;
  requests.push(JSON.parse(body));
  const first = requests.length === 1;
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  function send(delta, finish_reason) {
    const chunk = { id: "test", object: "chat.completion.chunk", created: 1, model: "fixture", choices: [{ index: 0, delta, finish_reason }] };
    response.write("data: " + JSON.stringify(chunk) + "\n\n");
  }
  send(first ? { role: "assistant", tool_calls: [{ index: 0, id: "testcall", type: "function",
    function: { name: "agterm_memory_add", arguments: JSON.stringify({ title: "Pi test", content: "Fixture only", kind: "fact" }) } }] }
    : { role: "assistant", content: "Finished" }, null);
  send({}, first ? "tool_calls" : "stop");
  response.end("data: [DONE]\n\n");
});
try {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  writeFileSync(join(dir, "models.json"), JSON.stringify({ providers: { localtest: {
    baseUrl: "http://127.0.0.1:" + server.address().port + "/v1", api: "openai-completions",
    apiKey: "local", models: [{ id: "fixture", contextWindow: 64000, maxTokens: 1024 }],
  } } }));
  const child = spawn("pi", ["--extension", join(mcp, "pi-extension.mjs"), "--provider", "localtest", "--model", "fixture",
    "--no-builtin-tools", "--no-context-files", "--print", "Save the test note."], {
    cwd: dir, timeout: 25000,
    env: { PATH: process.env.PATH, HOME: dir, PI_CODING_AGENT_DIR: dir, PI_OFFLINE: "1", PI_TELEMETRY: "0",
      AGTERM_PI_NODE: process.execPath, AGTERM_PI_BUNDLE: join(mcp, "agterm-mcp.bundle.mjs"),
      AGTERM_PI_RECORD: join(dir, "record.json"), AGTERM_PI_INSTRUCTIONS: "Fixture instructions",
      AGTERM_AGENT_TOOLS: "0", AGMUX_PROJECT_ID: "fixture", AGMUX_SESSION_ID: "test",
      AGMUX_MEMORY_STORE: join(dir, "memory.json"), AGMUX_HANDOFF_STORE: join(dir, "handoffs.json"),
      AGMUX_MEMORY_MD: join(dir, "MEMORY.md"), AGMUX_SESSIONS_MD: join(dir, "SESSIONS.md") },
  });
  child.stdin.end();
  let output = "";
  for (const stream of [child.stdout, child.stderr]) stream.on("data", bytes => { output += bytes; });
  const [status] = await once(child, "close");
  assert.equal(status, 0, output);
  assert.equal(requests.length, 2, output);
  assert.ok(requests[0].tools.some(t => t.function.name === "agterm_memory_add"));
  assert.match(JSON.stringify(requests[0].messages), /Fixture instructions/);
  assert.match(readFileSync(join(dir, "memory.json"), "utf8"), /Fixture only/);
  const record = JSON.parse(readFileSync(join(dir, "record.json"), "utf8"));
  assert.equal(record.window, 64000);
  assert.equal(record.model, "fixture");
  assert.match(readFileSync(record.file, "utf8"), /Finished/);
  console.log("Pi registered agterm tools, wrote an isolated memory and reported its session and context.");
} finally {
  server.close();
  rmSync(dir, { recursive: true, force: true });
}
