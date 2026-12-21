import { describe, expect, it, vi, afterEach } from "vitest";
import { DatabaseSync } from "node:sqlite";
import { readFileSync } from "node:fs";
import worker from "../src/index";
import { makeEnv, seedUser } from "./helpers/d1";
import { createDeviceToken, createSession } from "../src/session";
import { LIVE_TTL, PENDING_TTL } from "../src/routes/team-sessions";

async function fixture() {
  const env = makeEnv();
  for (const id of ["neel", "other"]) await seedUser(env, id);
  const tokens: Record<string, string> = {
    mac: await createDeviceToken(env, "neel", "mac-1", "Neel's MacBook Pro"),
    pc: await createDeviceToken(env, "neel", "pc-1", "agterm on INTELGAMER"),
    stranger: await createDeviceToken(env, "other", "pc-1", "Someone else"),
    web: await createSession(env, "neel"),
  };
  async function call(who: string, method: string, path: string, body?: unknown) {
    const headers: Record<string, string> = who === "web"
      ? { cookie: `__Host-agmux_teams=${tokens[who]}` }
      : { authorization: `Bearer ${tokens[who]}` };
    const response = await worker.fetch(new Request(`https://teams.agterm.dev/api/me${path}`,
      { method, headers, ...(body !== undefined ? { body: JSON.stringify(body) } : {}) }), env);
    return { status: response.status, ...await response.json() as any };
  }
  const report = (who: string, sessions: unknown[]) => call(who, "PUT", "/live-sessions", { sessions });
  const session = { key: "tab-1", agent: "claude", title: "Port to Windows", project: "C:\\Users\\neel\\src\\agterm", branch: "main", status: "working", canAsk: true };
  return { env, call, report, session };
}

afterEach(() => vi.useRealTimers());

describe("my machines", () => {
  it("adds the same tables to an existing database as the fresh schema", () => {
    const schema = readFileSync(new URL("../schema.sql", import.meta.url), "utf8");
    const migration = readFileSync(new URL("../migrations/020_my_machines.sql", import.meta.url), "utf8");
    const upgraded = new DatabaseSync(":memory:"), fresh = new DatabaseSync(":memory:");
    try {
      upgraded.exec(schema.slice(0, schema.indexOf("-- My machines:")));
      upgraded.exec(migration);
      fresh.exec(schema);
      for (const table of ["my_live_sessions", "my_session_requests"]) {
        expect(upgraded.prepare(`PRAGMA table_info(${table})`).all()).toEqual(fresh.prepare(`PRAGMA table_info(${table})`).all());
      }
    } finally { upgraded.close(); fresh.close(); }
  });

  it("lists the user's other machines' sessions, by machine name, without a team", async () => {
    const { call, report, session } = await fixture();
    expect((await report("pc", [session])).status).toBe(200);
    const listed = (await call("mac", "GET", "/live-sessions")).data.sessions;
    expect(listed).toHaveLength(1);
    expect(listed[0]).toMatchObject({ machine: "INTELGAMER", agent: "claude", project: "agterm", can_ask: true });
    expect(listed[0].session_id).toMatch(/^mm-[0-9a-f]{20}$/);
    // Not the caller's own machine, and never another user's.
    expect((await call("pc", "GET", "/live-sessions")).data.sessions).toEqual([]);
    expect((await call("stranger", "GET", "/live-sessions")).data.sessions).toEqual([]);
  });

  it("is for linked desktops only", async () => {
    const { call } = await fixture();
    expect((await call("web", "GET", "/live-sessions")).status).toBe(403);
  });

  it("drops sessions that stopped reporting", async () => {
    const { call, report, session } = await fixture();
    await report("pc", [session]);
    vi.useFakeTimers();
    vi.setSystemTime(Date.now() + (LIVE_TTL + 5) * 1000);
    expect((await call("mac", "GET", "/live-sessions")).data.sessions).toEqual([]);
  });

  it("delivers an ask to the target machine once and hands the answer back once", async () => {
    const { call, report, session } = await fixture();
    await report("pc", [session]);
    const [target] = (await call("mac", "GET", "/live-sessions")).data.sessions;
    const created = await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "ask", body: "Which branch?", effort: "low" });
    expect(created.status).toBe(201);
    expect(created.data).toMatchObject({ machine: "INTELGAMER", agent: "claude" });
    // Only the target machine claims it, once.
    expect((await call("mac", "POST", "/session-inbox", {})).data.requests).toEqual([]);
    const inbox = (await call("pc", "POST", "/session-inbox", {})).data.requests;
    expect(inbox).toEqual([{ id: created.data.id, sessionKey: "tab-1", kind: "ask", body: "Which branch?", effort: "low", from: "Neel's MacBook Pro" }]);
    expect((await call("pc", "POST", "/session-inbox", {})).data.requests).toEqual([]);
    expect((await call("mac", "GET", `/session-requests/${created.data.id}`)).data.status).toBe("claimed");
    // Another user can't read or answer it.
    expect((await call("stranger", "POST", `/session-requests/${created.data.id}/answer`, { answer: "x" })).status).toBe(404);
    expect((await call("pc", "POST", `/session-requests/${created.data.id}/answer`, { answer: "main" })).status).toBe(200);
    expect((await call("stranger", "GET", `/session-requests/${created.data.id}`)).status).toBe(404);
    expect((await call("mac", "GET", `/session-requests/${created.data.id}`)).data).toMatchObject({ status: "answered", answer: "main" });
    expect((await call("mac", "GET", `/session-requests/${created.data.id}`)).status).toBe(404);
  });

  it("refuses asks to sessions that can't be copied, and messages need no opt-in", async () => {
    const { call, report, session } = await fixture();
    await report("pc", [{ ...session, agent: "opencode", canAsk: false }]);
    const [target] = (await call("mac", "GET", "/live-sessions")).data.sessions;
    expect((await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "ask", body: "?" })).status).toBe(400);
    expect((await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "message", body: "I moved main" })).status).toBe(201);
    expect((await call("pc", "POST", "/session-inbox", {})).data.requests[0]).toMatchObject({ kind: "message", body: "I moved main" });
  });

  it("can't reach another user's sessions by id", async () => {
    const { call, report, session } = await fixture();
    await report("stranger", [session]);
    await report("pc", [session]);
    const [mine] = (await call("mac", "GET", "/live-sessions")).data.sessions;
    expect((await call("stranger", "POST", `/live-sessions/${mine.session_id}/requests`, { kind: "message", body: "hi" })).status).toBe(404);
  });

  it("fails a request no machine picked up, and caps open requests", async () => {
    const { call, report, session } = await fixture();
    await report("pc", [session]);
    const [target] = (await call("mac", "GET", "/live-sessions")).data.sessions;
    const ids: string[] = [];
    for (let i = 0; i < 5; i++) ids.push((await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "message", body: `m${i}` })).data.id);
    expect((await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "message", body: "one more" })).status).toBe(429);
    vi.useFakeTimers();
    vi.setSystemTime(Date.now() + (PENDING_TTL + 5) * 1000);
    expect((await call("mac", "GET", `/session-requests/${ids[0]}`)).data.status).toBe("failed");
  });
});
