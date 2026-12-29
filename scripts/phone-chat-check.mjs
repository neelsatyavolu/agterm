// Stands in for the relay and agterm Remote: opens each agent in a tab, sends one message and waits for
// the answer in the Chat rows the Mac sends. Run by phone-chat-check.sh.
import { createRequire } from "node:module";
const { WebSocketServer } = createRequire(process.env.RELAY_DIR + "/")("ws");
const agents = process.argv[2].split(","), folder = process.argv[3], seconds = +process.argv[4];
const tabs = {}, t0 = Date.now(); let begun = false;
const at = () => ((Date.now() - t0) / 1000).toFixed(0) + "s";
const wss = new WebSocketServer({ port: 8797, host: "127.0.0.1" });
wss.on("connection", (ws) => {
  const send = (m) => ws.send(JSON.stringify(m));
  ws.on("message", (raw) => {
    const m = JSON.parse(raw);
    if (m.type === "hello") {
      send({ type: "hello.ok" });
      if (!begun) { begun = true; setTimeout(() => agents.forEach((a) => send({ type: "thread.create", provider: a, projectId: folder, requestId: a })), 2500); }
    }
    if (m.type === "thread.created") {
      const a = m.requestId, id = m.thread.id; tabs[id] = { a, rows: [], state: "opened" };
      send({ type: "thread.subscribe", threadId: id, lease: true });
      setTimeout(() => send({ type: "thread.subscribe", threadId: id, screen: true }), Math.max(seconds - 40, 5) * 1000);
      setInterval(() => send({ type: "thread.subscribe", threadId: id, lease: true, renew: true }), 20000);
      setTimeout(() => { const t = tabs[id]; t.state = t.row?.needsApproval ? "asking at start, not sent" : "sent";
        if (t.state === "sent") send({ type: "message.send", threadId: id, text: "Reply with the word PONG spelled backwards and nothing else." }); }, 22000);
    }
    if (m.type === "threads.snapshot") for (const r of m.threads) if (tabs[r.id]) tabs[r.id].row = r;
    const watched = m.type === "timeline.snapshot" && m.screen && tabs[m.threadId.replace("screen:", "")];
    if (watched) watched.screen = m.screen.lines.map((runs) => runs.map((r) => r.t).join("")).join("\n");
    if (m.type === "timeline.snapshot" && tabs[m.threadId]) {
      const t = tabs[m.threadId], screen = m.entries.some((e) => e.id.startsWith("screen-"));
      if (!screen) { t.rows = m.entries;
        if (!t.done && m.entries.some((e) => e.kind === "assistant" && /gnop/i.test(e.text))) { t.done = at(); console.log("OK", t.a, t.done); } }
    }
    if (m.type === "error") { console.log("error", tabs[m.threadId]?.a ?? m.requestId, m.message); }
  });
});
const finish = () => { for (const t of Object.values(tabs)) {
  console.log("==", t.a, t.done ? "ANSWER IN CHAT" : "no answer", "|", t.state, "| agent:", t.row?.agterm?.agent, t.row?.agterm?.status, t.row?.model, "|", t.rows.map((e) => e.kind + ":" + (e.text ?? e.lead).slice(0, 60)).join(" / "));
  if (!t.done) console.log((t.screen ?? "").split("\n").filter((l) => l.trim()).slice(-14).map((l) => "    " + l.slice(0, 130)).join("\n")); }
  process.exit(0); };
setInterval(() => { if (Object.values(tabs).length === agents.length && Object.values(tabs).every((t) => t.done)) finish(); }, 1000);
setTimeout(finish, seconds * 1000);
