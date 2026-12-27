/**
 * My machines: a user's own desktops (Macs and Windows PCs linked to the same account) list
 * their live agent sessions to each other, and their agents (through consult) can ask a
 * read-only copy of one or message one. Scoped to the user, not a team, and desktop-only:
 * every call needs a device token. The target desktop does the work, as with team sessions.
 * See docs/my-machines.md.
 */
import type { Env } from "../env";
import type { Principal } from "../session";
import { HttpError, badRequest, forbidden, notFound, json, readJson } from "../http";
import { newId, sha256 } from "../crypto";
import { parseReported, text, LIVE_TTL, PENDING_TTL, CLAIMED_TTL } from "./team-sessions";

const KEEP_TTL = 60 * 60;
const MAX_SESSIONS = 50;
const MAX_OPEN = 5;
const MAX_QUESTION = 8_000;
const MAX_MESSAGE = 4_000;
const MAX_ANSWER = 100_000;
const MAX_ERROR = 500;
/** Computers report every 30 s, but a row is only written this often. */
const COMPUTER_WRITE_EVERY = 60;
const COMPUTER_TTL = LIVE_TTL + COMPUTER_WRITE_EVERY;
/** How long a computer has to answer "Allow?". */
const LINK_TTL = 5 * 60;
/** A link request's body: the asking computer's one-time X25519 key, base64url. */
const LINK_KEY = /^[A-Za-z0-9_-]{43}$/;
const LINK_SESSION = "computer";
const EFFORTS = new Set(["low", "medium", "high"]);

const now = () => Math.floor(Date.now() / 1000);
const noStore = (data: unknown, status = 200) => json(data, { status, headers: { "cache-control": "no-store" } });

function requireDevice(principal: Principal): string {
  if (principal.via !== "device" || !principal.deviceId) throw forbidden("Only a linked desktop can do that.");
  return principal.deviceId;
}

/** The name this desktop linked with, else a generic one. */
async function machineName(env: Env, userId: string, deviceId: string): Promise<string> {
  const row = await env.DB.prepare(
    `SELECT device_label FROM device_tokens WHERE user_id = ? AND device_id = ? AND revoked_at IS NULL
     ORDER BY created_at DESC LIMIT 1`,
  ).bind(userId, deviceId).first<{ device_label: string | null }>();
  // Desktops link as "agterm on <computer>"; the computer's name is what reads well in a list.
  return text(row?.device_label?.replace(/^agterm on /i, ""), 100) ?? "Another computer";
}

async function publicId(userId: string, deviceId: string, sessionKey: string): Promise<string> {
  return "mm-" + (await sha256(`me\u0000${userId}\u0000${deviceId}\u0000${sessionKey}`)).slice(0, 20);
}

export async function putLive(req: Request, env: Env, principal: Principal): Promise<Response> {
  const deviceId = requireDevice(principal);
  const body = await readJson<{ sessions?: unknown; computer?: { system?: unknown } | null }>(req);
  if (!Array.isArray(body.sessions)) throw badRequest("sessions must be a list.");
  if (body.sessions.length > MAX_SESSIONS) throw badRequest(`At most ${MAX_SESSIONS} sessions.`);
  const sessions = body.sessions.map(parseReported);
  const machine = await machineName(env, principal.userId, deviceId);
  const at = now();
  const statements = [env.DB.prepare("DELETE FROM my_live_sessions WHERE user_id = ? AND device_id = ?").bind(principal.userId, deviceId)];
  for (const s of sessions) {
    statements.push(env.DB.prepare(
      `INSERT OR REPLACE INTO my_live_sessions
         (user_id, device_id, session_key, public_id, machine, agent, title, project, branch, status, can_ask, reported_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    ).bind(principal.userId, deviceId, s.key, await publicId(principal.userId, deviceId, s.key), machine, s.agent, s.title,
      s.project, s.branch, s.status, s.canAsk ? 1 : 0, at));
  }
  // Sent by apps that can answer a link request.
  const system = body.computer?.system;
  if (system === "mac" || system === "windows") {
    statements.push(env.DB.prepare(
      `INSERT INTO my_computers (user_id, device_id, public_id, system, reported_at) VALUES (?, ?, ?, ?, ?)
       ON CONFLICT (user_id, device_id) DO UPDATE SET system = excluded.system, reported_at = excluded.reported_at
       WHERE my_computers.reported_at <= excluded.reported_at - ? OR my_computers.system <> excluded.system`,
    ).bind(principal.userId, deviceId, await publicId(principal.userId, deviceId, LINK_SESSION), system, at, COMPUTER_WRITE_EVERY));
  }
  await env.DB.batch(statements);
  return noStore({ count: sessions.length, liveSeconds: LIVE_TTL });
}

interface LiveRow {
  public_id: string; device_id: string; session_key: string; machine: string; agent: string; title: string | null;
  project: string | null; branch: string | null; status: string; can_ask: number; reported_at: number;
}

export async function listLive(env: Env, principal: Principal): Promise<Response> {
  const deviceId = requireDevice(principal);
  const rows = await env.DB.prepare(
    `SELECT * FROM my_live_sessions WHERE user_id = ? AND device_id <> ? AND reported_at >= ?
     ORDER BY machine COLLATE NOCASE, reported_at DESC`,
  ).bind(principal.userId, deviceId, now() - LIVE_TTL).all<LiveRow>();
  const sessions = (rows.results ?? []).map((r) => ({
    session_id: r.public_id,
    machine: r.machine,
    agent: r.agent,
    title: r.title,
    project: r.project,
    branch: r.branch,
    status: r.status,
    can_ask: !!r.can_ask,
    last_reported: new Date(r.reported_at * 1000).toISOString(),
  }));
  return noStore({ sessions });
}

interface ComputerRow { public_id: string; device_id: string; system: string }

/** The user's other computers that are on and can be asked to connect. */
export async function listComputers(env: Env, principal: Principal): Promise<Response> {
  const deviceId = requireDevice(principal);
  const rows = await env.DB.prepare(
    `SELECT public_id, device_id, system FROM my_computers WHERE user_id = ? AND device_id <> ? AND reported_at >= ?`,
  ).bind(principal.userId, deviceId, now() - COMPUTER_TTL).all<ComputerRow>();
  const computers = await Promise.all((rows.results ?? []).map(async (r) => ({
    id: r.public_id, name: await machineName(env, principal.userId, r.device_id), system: r.system,
  })));
  return noStore({ computers: computers.sort((a, b) => a.name.localeCompare(b.name)) });
}

/**
 * Asks another of the user's computers to let this one in. It carries this computer's one-time public
 * key; the answer is that computer's pairing code, encrypted to it, so this server can't read it.
 */
export async function createLink(req: Request, env: Env, principal: Principal, computerId: string): Promise<Response> {
  const deviceId = requireDevice(principal);
  const key = (await readJson<{ key?: unknown }>(req)).key;
  if (typeof key !== "string" || !LINK_KEY.test(key)) throw badRequest("key must be an X25519 public key.");
  const target = await env.DB.prepare("SELECT device_id FROM my_computers WHERE user_id = ? AND public_id = ? AND reported_at >= ?")
    .bind(principal.userId, computerId, now() - COMPUTER_TTL).first<{ device_id: string }>();
  if (!target) throw notFound("That computer isn't on, or agterm isn't open there.");
  if (target.device_id === deviceId) throw badRequest("That is this computer.");
  const id = await insertRequest(env, principal.userId, deviceId, target.device_id, LINK_SESSION, "link", key, null);
  return noStore({ id, expiresInSeconds: LINK_TTL }, 201);
}

export async function createRequest(req: Request, env: Env, principal: Principal, sessionId: string): Promise<Response> {
  const deviceId = requireDevice(principal);
  const body = await readJson<{ kind?: unknown; body?: unknown; effort?: unknown }>(req);
  const kind = body.kind;
  if (kind !== "ask" && kind !== "message") throw badRequest("kind must be ask or message.");
  const max = kind === "ask" ? MAX_QUESTION : MAX_MESSAGE;
  if (typeof body.body === "string" && body.body.trim().length > max) throw badRequest(`Keep it under ${max} characters.`);
  const content = text(body.body, max);
  if (!content) throw badRequest(kind === "ask" ? "The question is empty." : "The message is empty.");
  const effort = typeof body.effort === "string" && EFFORTS.has(body.effort) ? body.effort : null;
  const target = await env.DB.prepare("SELECT * FROM my_live_sessions WHERE user_id = ? AND public_id = ? AND reported_at >= ?")
    .bind(principal.userId, sessionId, now() - LIVE_TTL).first<LiveRow>();
  if (!target) throw notFound("That session isn't live any more; call list_sessions again.");
  if (target.device_id === deviceId) throw badRequest("That session is on this computer.");
  if (kind === "ask" && !target.can_ask) throw badRequest(`A copy of this ${target.agent} session can't be asked; send it a message instead.`);
  const id = await insertRequest(env, principal.userId, deviceId, target.device_id, target.session_key, kind, content, effort);
  return noStore({ id, machine: target.machine, agent: target.agent }, 201);
}

async function insertRequest(env: Env, userId: string, deviceId: string, toDeviceId: string, sessionKey: string,
  kind: "ask" | "message" | "link", content: string, effort: string | null): Promise<string> {
  const id = newId("mmr");
  const at = now();
  const fromMachine = await machineName(env, userId, deviceId);
  // One statement, so concurrent requests can't all see room under the cap.
  const inserted = await env.DB.prepare(
    `INSERT INTO my_session_requests
       (id, user_id, from_device_id, from_machine, to_device_id, session_key, kind, body, effort, status, created_at)
     SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?
     WHERE (SELECT COUNT(*) FROM my_session_requests
            WHERE user_id = ? AND from_device_id = ?
              AND ((status = 'pending' AND created_at >= ?) OR (status = 'claimed' AND claimed_at >= ?))) < ?`,
  ).bind(id, userId, deviceId, fromMachine, toDeviceId, sessionKey, kind, content, effort, at,
    userId, deviceId, at - PENDING_TTL, at - CLAIMED_TTL, MAX_OPEN).run();
  if (inserted.meta.changes !== 1) {
    throw new HttpError(429, `This computer already has ${MAX_OPEN} requests waiting; wait for one to finish.`, "rate_limited");
  }
  return id;
}

interface RequestRow { id: string; from_device_id: string; status: string; answer: string | null; error: string | null; kind: string }

export async function getRequest(env: Env, principal: Principal, id: string): Promise<Response> {
  const deviceId = requireDevice(principal);
  await expire(env);
  const row = await env.DB.prepare(
    "SELECT id, from_device_id, status, answer, error, kind FROM my_session_requests WHERE id = ? AND user_id = ?",
  ).bind(id, principal.userId).first<RequestRow>();
  if (!row || row.from_device_id !== deviceId) throw notFound("No such request.");
  const done = row.status === "answered" || row.status === "failed";
  // An answer is handed over once and then dropped.
  if (done) await env.DB.prepare("DELETE FROM my_session_requests WHERE id = ?").bind(id).run();
  return noStore({ id, kind: row.kind, status: row.status, answer: row.answer, error: row.error });
}

/** Fails stale requests and purges old ones and stale sessions; runs on every poll and hourly. */
export async function expire(env: Env, at = now()): Promise<void> {
  await env.DB.batch([
    env.DB.prepare(
      `UPDATE my_session_requests SET status = 'failed', body = '', finished_at = ?,
         error = 'That computer didn''t pick this up; it may be asleep or offline.'
       WHERE status = 'pending' AND created_at < ?`,
    ).bind(at, at - PENDING_TTL),
    env.DB.prepare(
      `UPDATE my_session_requests SET status = 'failed', finished_at = ?, error = 'No answer came back in time.'
       WHERE status = 'claimed' AND claimed_at < CASE kind WHEN 'link' THEN ? ELSE ? END`,
    ).bind(at, at - LINK_TTL, at - CLAIMED_TTL),
    env.DB.prepare("DELETE FROM my_session_requests WHERE created_at < ?").bind(at - KEEP_TTL),
    env.DB.prepare("DELETE FROM my_live_sessions WHERE reported_at < ?").bind(at - LIVE_TTL),
  ]);
}

interface InboxRow { id: string; session_key: string; kind: string; body: string; effort: string | null; from_machine: string }

/** The calling desktop's new requests, each claimed exactly once. */
export async function claimInbox(env: Env, principal: Principal): Promise<Response> {
  const deviceId = requireDevice(principal);
  await expire(env);
  const rows = await env.DB.prepare(
    `SELECT id, session_key, kind, body, effort, from_machine FROM my_session_requests
     WHERE user_id = ? AND to_device_id = ? AND status = 'pending' ORDER BY created_at LIMIT 5`,
  ).bind(principal.userId, deviceId).all<InboxRow>();
  const claimed = [];
  for (const r of rows.results ?? []) {
    const update = await env.DB.prepare(
      "UPDATE my_session_requests SET status = 'claimed', claimed_at = ?, body = '' WHERE id = ? AND status = 'pending'",
    ).bind(now(), r.id).run();
    if (update.meta.changes !== 1) continue;
    claimed.push({ id: r.id, sessionKey: r.session_key, kind: r.kind, body: r.body, effort: r.effort, from: r.from_machine });
  }
  return noStore({ requests: claimed });
}

export async function answerRequest(req: Request, env: Env, principal: Principal, id: string): Promise<Response> {
  const deviceId = requireDevice(principal);
  const body = await readJson<{ answer?: unknown; error?: unknown }>(req);
  const answer = text(body.answer, MAX_ANSWER);
  const error = text(body.error, MAX_ERROR);
  if (!answer && !error) throw badRequest("Send an answer or an error.");
  const update = await env.DB.prepare(
    `UPDATE my_session_requests SET status = ?, answer = ?, error = ?, finished_at = ?
     WHERE id = ? AND user_id = ? AND to_device_id = ? AND status = 'claimed'`,
  ).bind(answer ? "answered" : "failed", answer, answer ? null : error, now(), id, principal.userId, deviceId).run();
  if (update.meta.changes !== 1) throw notFound("That request isn't waiting for this computer's answer.");
  return noStore({ ok: true });
}
