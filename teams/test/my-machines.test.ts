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
      upgraded.exec("DROP INDEX idx_identities_email; ALTER TABLE identities DROP COLUMN email");
      upgraded.exec(migration);
      fresh.exec(schema);
      upgraded.exec("INSERT INTO users (id, display_name, email, avatar_color, created_at) VALUES ('u', 'U', 'u@example.test', '#fff', '2026')");
      upgraded.exec("INSERT INTO identities VALUES ('github', '1', 'u', '2026')");
      upgraded.exec(`INSERT INTO my_session_requests (id, user_id, from_device_id, from_machine, to_device_id, session_key, kind, body, status, created_at)
        VALUES ('r', 'u', 'a', 'A', 'b', 's', 'ask', 'hi', 'pending', 1)`);
      upgraded.exec(readFileSync(new URL("../migrations/021_xanom_and_my_computers.sql", import.meta.url), "utf8"));
      expect(upgraded.prepare("SELECT user_id, email FROM identities").all()).toEqual([{ user_id: "u", email: "u@example.test" }]);
      expect(upgraded.prepare("SELECT body FROM my_session_requests").get()).toMatchObject({ body: "hi" });
      upgraded.exec("INSERT INTO identities VALUES ('xanom', 'xa_1', 'u', '2026', NULL)");
      const indexes = (db: DatabaseSync) => db.prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE 'idx_%' ORDER BY name").all();
      expect(indexes(upgraded)).toEqual(indexes(fresh));
      for (const table of ["my_live_sessions", "my_session_requests", "identities", "my_computers"]) {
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

  const key = "k".repeat(43);
  const online = (call: Awaited<ReturnType<typeof fixture>>["call"], who: string, system: string) =>
    call(who, "PUT", "/live-sessions", { sessions: [], computer: { system } });

  it("lists the user's other computers that can be asked to connect, even with no agents open", async () => {
    const { call, report } = await fixture();
    await online(call, "pc", "windows");
    await online(call, "stranger", "mac");
    // An older app doesn't say it can be asked.
    await report("mac", []);
    const { computers } = (await call("mac", "GET", "/computers")).data;
    expect(computers).toEqual([{ id: expect.stringMatching(/^mm-/), name: "INTELGAMER", system: "windows" }]);
    expect((await call("pc", "GET", "/computers")).data.computers).toEqual([]);
    expect((await call("web", "GET", "/computers")).status).toBe(403);
  });

  it("writes a computer's row at most once a minute, and drops it once it stops reporting", async () => {
    const { env, call } = await fixture();
    vi.useFakeTimers();
    const start = Date.now();
    const reported = async () => (await env.DB.prepare("SELECT reported_at FROM my_computers").first<{ reported_at: number }>())!.reported_at;
    await online(call, "pc", "windows");
    const first = await reported();
    vi.setSystemTime(start + 31_000);
    await online(call, "pc", "windows");
    expect(await reported()).toBe(first);
    vi.setSystemTime(start + 62_000);
    await online(call, "pc", "windows");
    expect(await reported()).toBeGreaterThan(first);
    vi.setSystemTime(start + 62_000 + 185_000);
    expect((await call("mac", "GET", "/computers")).data.computers).toEqual([]);
  });

  it("carries a link request and its sealed answer between two of the user's computers", async () => {
    const { call } = await fixture();
    await online(call, "pc", "windows");
    const [pc] = (await call("mac", "GET", "/computers")).data.computers;
    expect((await call("mac", "POST", `/computers/${pc.id}/link`, { key: "short" })).status).toBe(400);
    expect((await call("stranger", "POST", `/computers/${pc.id}/link`, { key })).status).toBe(404);
    expect((await call("pc", "POST", `/computers/${pc.id}/link`, { key })).status).toBe(400);
    const asked = await call("mac", "POST", `/computers/${pc.id}/link`, { key });
    expect(asked.status).toBe(201);
    const [request] = (await call("pc", "POST", "/session-inbox", {})).data.requests;
    expect(request).toMatchObject({ kind: "link", body: key, from: "Neel's MacBook Pro" });
    await call("pc", "POST", `/session-requests/${request.id}/answer`, { answer: "sealed" });
    expect((await call("mac", "GET", `/session-requests/${asked.data.id}`)).data).toMatchObject({ status: "answered", answer: "sealed" });
  });

  it("gives up on a link nobody allows after five minutes, but not on a long ask", async () => {
    const { call, report, session } = await fixture();
    await online(call, "pc", "windows");
    await report("pc", [session]);
    const [pc] = (await call("mac", "GET", "/computers")).data.computers;
    const [target] = (await call("mac", "GET", "/live-sessions")).data.sessions;
    const link = await call("mac", "POST", `/computers/${pc.id}/link`, { key });
    const ask = await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "ask", body: "?" });
    await call("pc", "POST", "/session-inbox", {});
    vi.useFakeTimers();
    vi.setSystemTime(Date.now() + 301_000);
    expect((await call("mac", "GET", `/session-requests/${link.data.id}`)).data.status).toBe("failed");
    expect((await call("mac", "GET", `/session-requests/${ask.data.id}`)).data.status).toBe("claimed");
  });

  it("doesn't take a link through the session route", async () => {
    const { call, report, session } = await fixture();
    await report("pc", [session]);
    const [target] = (await call("mac", "GET", "/live-sessions")).data.sessions;
    expect((await call("mac", "POST", `/live-sessions/${target.session_id}/requests`, { kind: "link", body: key })).status).toBe(400);
  });
});
