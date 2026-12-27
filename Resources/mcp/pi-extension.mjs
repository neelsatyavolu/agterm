// Pi loads this extension for the life of one session. Keep the MCP process and
// its requests scoped to that session, including /new, /resume and /reload.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdirSync, renameSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

function connect(node, bundle) {
  const child = spawn(node, [bundle], { stdio: ["pipe", "pipe", "ignore"], windowsHide: true });
  let next = 0;
  let failure;
  const pending = new Map();
  function stop(error = new Error("agterm disconnected")) {
    if (failure) return;
    failure = error;
    for (const request of pending.values()) request.reject(error);
    child.kill();
  }
  child.on("error", stop);
  child.stdin.on("error", stop);
  child.on("close", () => stop());
  const lines = createInterface({ input: child.stdout });
  lines.on("error", stop);
  lines.on("line", line => {
    let message;
    try { message = JSON.parse(line); } catch { return; }
    const request = pending.get(message.id);
    if (!request) return;
    if (message.error) request.reject(new Error(message.error.message));
    else request.resolve(message.result);
  });
  function send(message) {
    if (!failure) child.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\n");
  }
  function call(method, params, signal) {
    if (failure) return Promise.reject(failure);
    const id = ++next;
    return new Promise((resolve, reject) => {
      function finish(fn, value) {
        pending.delete(id);
        clearTimeout(timer);
        signal?.removeEventListener("abort", abort);
        fn(value);
      }
      function abort() {
        send({ method: "notifications/cancelled", params: { requestId: id } });
        finish(reject, new Error("agterm request cancelled"));
      }
      const timer = method === "tools/call" ? undefined : setTimeout(abort, 8000);
      pending.set(id, { resolve: value => finish(resolve, value), reject: error => finish(reject, error) });
      signal?.addEventListener("abort", abort, { once: true });
      if (signal?.aborted) return abort();
      send({ id, method, params });
    });
  }
  return { call, send, stop };
}

export default async function agterm(pi) {
  const env = process.env;
  const record = env.AGTERM_PI_RECORD;
  const prefix = (env.AGTERM_PI_NAME || "agterm").replaceAll("-", "_") + "_";
  let working = false;
  function report(state, ctx) {
    const name = ctx.sessionManager.getSessionName()?.slice(0, 48);
    const title = name ? ":title=" + Buffer.from(name).toString("base64") : "";
    if (process.stdout.isTTY) process.stdout.write(`\x1b]7501;state=${state}:app=pi${title}\x1b\\`);
    if (!record || state === "clear") return;
    try {
      const usage = ctx.getContextUsage();
      const temp = record + "." + process.pid;
      mkdirSync(dirname(record), { recursive: true });
      writeFileSync(temp, JSON.stringify({
        pid: process.pid, file: ctx.sessionManager.getSessionFile() ?? null,
        used: usage?.tokens ?? null, window: usage?.contextWindow ?? ctx.model?.contextWindow ?? null,
        model: ctx.model?.id ?? null,
      }), { mode: 0o600 });
      renameSync(temp, record);
    } catch { /* A read-only state directory must not stop Pi. */ }
  }
  pi.on("session_start", (_, ctx) => report("idle", ctx));
  pi.on("agent_start", (_, ctx) => { working = true; report("working", ctx); });
  pi.on("agent_end", (event, ctx) => {
    working = false;
    report(event.messages.at(-1)?.stopReason === "error" ? "error" : "done", ctx);
  });
  for (const event of ["turn_end", "model_select", "session_compact", "session_tree"]) {
    pi.on(event, (_, ctx) => report(working ? "working" : "idle", ctx));
  }
  const client = connect(env.AGTERM_PI_NODE, env.AGTERM_PI_BUNDLE);
  pi.on("session_shutdown", (_, ctx) => { client.stop(); report("clear", ctx); });
  try {
    await client.call("initialize", { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "pi", version: "1" } });
    client.send({ method: "notifications/initialized" });
    const { tools } = await client.call("tools/list", {});
    for (const tool of tools) {
      pi.registerTool({
        name: prefix + tool.name, label: "agterm · " + tool.name, description: tool.description,
        parameters: tool.inputSchema,
        async execute(_id, args, signal) {
          const result = await client.call("tools/call", { name: tool.name, arguments: args }, signal);
          if (result.isError) throw new Error(result.content.map(part => part.text).join("\n"));
          return { content: result.content, details: {} };
        },
      });
    }
    const instructions = env.AGTERM_PI_INSTRUCTIONS || "";
    pi.on("before_agent_start", event => ({
      systemPrompt: event.systemPrompt + "\n\n" + instructions + "\nPi prefixes every agterm tool with " + prefix + " (for example, " + prefix + "list_sessions).",
    }));
  } catch (error) {
    client.stop();
    pi.on("session_start", (_, ctx) => ctx.ui.notify("agterm tools unavailable: " + error.message, "warning"));
  }
}
