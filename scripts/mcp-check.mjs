#!/usr/bin/env node
// Drives agterm's MCP server (Resources/mcp/agterm-mcp.bundle.mjs) against a running agterm, as an
// agent in one of its tabs would, and prints one line per check. Works on macOS and Windows.
// Usage: node scripts/mcp-check.mjs <bundle> <socket> <caller tab id> [<agent tab id> <done file>]
// With an agent tab it also sends that agent a long message and writes its last word to <done file>
// (the Mac's AGTERM_COORD_CHECK=1 self-test waits for it).
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";

const [bundle, socket, caller, agentTab, doneFile] = process.argv.slice(2);
if (!caller) {
  console.error("usage: mcp-check.mjs <bundle> <socket> <caller tab id> [<agent tab id> <done file>]");
  process.exit(2);
}
const windows = process.platform === "win32";
const dir = mkdtempSync(path.join(os.tmpdir(), "agterm-mcp-check-"));
const env = {
  ...process.env, AGTERM_TEAM_SOCK: socket, AGTERM_TAB_ID: caller, AGMUX_PROJECT_ID: "check", AGMUX_MEMORY_STORE: path.join(dir, "store", "memory.json"),
  AGMUX_HANDOFF_STORE: path.join(dir, "store", "handoffs.json"), AGMUX_MEMORY_MD: path.join(dir, "store", "MEMORY.md"), AGMUX_SESSIONS_MD: path.join(dir, "store", "SESSIONS.md"),
};
const child = spawn(process.execPath, [bundle], { env, stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
const waiting = new Map();
let buffer = "", next = 1, failures = 0;
child.stdout.setEncoding("utf8").on("data", (chunk) => {
  buffer += chunk;
  for (let nl; (nl = buffer.indexOf("\n")) >= 0; buffer = buffer.slice(nl + 1)) {
    const message = JSON.parse(buffer.slice(0, nl));
    waiting.get(message.id)?.(message);
  }
});
const rpc = (method, params) => new Promise((resolve) => {
  waiting.set(next, resolve);
  child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: next++, method, params }) + "\n");
});
const call = async (name, args = {}) => {
  const { result, error } = await rpc("tools/call", { name, arguments: args });
  return { failed: Boolean(error || result?.isError), text: result?.content?.[0]?.text ?? error?.message ?? "", data: result?.structuredContent };
};
const check = (name, ok, detail = "") => {
  if (!ok) failures++;
  const shown = JSON.stringify(String(detail)).slice(0, 500);
  console.log(`mcp: ${ok ? "ok  " : "FAIL"} ${name}${ok || !detail ? "" : `: ${shown}`}`);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(ok, seconds) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(500)) if (await ok()) return true;
  return false;
}

await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1" } });
const tools = (await rpc("tools/list", {})).result.tools.map((t) => t.name);
console.log(`mcp: ${tools.length} tools: ${tools.join(", ")}`);

const status = await call("agterm_status");
check("agterm_status knows the caller's tab", status.data?.tab?.tab_id === caller, status.text);
const tabs = await call("read_tab");
check("read_tab lists tabs", tabs.data?.tabs?.some((t) => t.tab_id === caller), tabs.text);

const opened = await call("open_tab", { command: "echo agterm-mcp-check", title: "Check tab", cwd: os.homedir() });
const id = opened.data?.tab_id;
check("open_tab opens a shell", Boolean(id), opened.text);
const reads = async (text) => (await call("read_tab", { tab_id: id, lines: 40 })).text.split("\n").some((l) => l.trim() === text);
check("read_tab reads the command's output", await until(() => reads("agterm-mcp-check"), 20), (await call("read_tab", { tab_id: id })).text);
await call("type_in_tab", { tab_id: id, text: "echo typed-$(echo ok)".replace("$(echo ok)", windows ? "ok" : "$(echo ok)") });
check("type_in_tab types into it", await until(() => reads("typed-ok"), 10), (await call("read_tab", { tab_id: id })).text);
check("type_in_tab refuses a tab it didn't open", (await call("type_in_tab", { tab_id: caller, text: "x" })).failed);
check("close_tab refuses a tab it didn't open", (await call("close_tab", { tab_id: caller })).failed);
check("close_tab closes it", !(await call("close_tab", { tab_id: id })).failed);
check("the tab is gone", await until(async () => (await call("read_tab", { tab_id: id })).failed, 5));
check("open_tab refuses an unknown agent", (await call("open_tab", { agent: "nope" })).failed);
const usage = await call("get_usage");
check("get_usage answers", Array.isArray(usage.data?.tabs), usage.text);
check("notify_user answers", !(await call("notify_user", { message: "agterm MCP check" })).failed);

await call("memory_add", { title: "Check entry", content: "zebra", kind: "fact" });
check("memory saves and searches", /Check entry/.test((await call("memory_search", { query: "zebra" })).text));
const posted = await call("broadcast", { kind: "note", text: "mcp check" });
check("the board takes a note", !posted.failed, posted.text);

// The Windows self-test signs agterm in to a stand-in agterm Teams with one teammate, Ana.
const team = await call("list_team_sessions");
const theirs = team.data?.sessions?.find((s) => s.member === "Ana");
if (process.env.AGTERM_TEAMS_URL?.startsWith("http://127.0.0.1")) {
  check("list_team_sessions shows a teammate's session", Boolean(theirs), team.text);
  const answer = await call("ask_team_session", { session_id: theirs?.session_id, question: "What is the queue called?" });
  check("ask_team_session brings the answer back", answer.data?.answer === "The queue is called jobs.", answer.text);
  const told = await call("message_team_session", { session_id: theirs?.session_id, message: "Thanks" });
  check("message_team_session sends", !told.failed, told.text);
  check("broadcast goes to the team's board", /tb_team/.test(JSON.stringify(posted)), posted.text);
}

if (agentTab) {
  const sessions = await call("list_sessions");
  check("list_sessions shows the agent", sessions.data?.sessions?.some((s) => s.session_id === agentTab), sessions.text);
  const word = `end-${Date.now()}`;
  const sent = await call("send_message", { session_id: agentTab, message: `${"A long message has to arrive in one piece. ".repeat(60)}${word}` });
  check("send_message sends 2,600 characters", !sent.failed, sent.text);
  const waited = await call("wait_for_session", { session_id: agentTab, timeout_seconds: 30 });
  check("wait_for_session returns", !waited.failed, waited.text);
  if (doneFile) writeFileSync(doneFile, word);
}
child.stdin.end();
console.log(failures ? `mcp: ${failures} failed` : "mcp: all checks passed");
process.exit(failures ? 1 : 0);
