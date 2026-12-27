import { afterEach, describe, expect, it, vi } from "vitest";
import worker from "../src/index";
import { sha256Base64Url } from "../src/crypto";
import { makeEnv, seedTeam, seedUser } from "./helpers/d1";

const ORIGIN = "https://teams.agterm.dev";
const keys = { XANOM_CLIENT_ID: "agterm", XANOM_CLIENT_SECRET: "s", GITHUB_CLIENT_ID: "g", GITHUB_CLIENT_SECRET: "s", GOOGLE_CLIENT_ID: "o", GOOGLE_CLIENT_SECRET: "s" };
type Env = ReturnType<typeof makeEnv>;

/** The providers' token and profile endpoints; `profile` is what they say about who signed in. */
function provider(profile: Record<string, unknown>) {
  const sent: URLSearchParams[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    if (/token/.test(url)) {
      sent.push(init!.body as URLSearchParams);
      return Response.json({ access_token: "t" });
    }
    return Response.json(profile);
  });
  return sent;
}

const cookieOf = (response: Response, name: string) =>
  response.headers.getSetCookie().find((c) => c.startsWith(`${name}=`) && !/Max-Age=0/.test(c))?.split(";")[0];

async function signIn(env: Env, name: string, profile: Record<string, unknown>, session?: string) {
  const sent = provider(profile);
  const start = await worker.fetch(new Request(`${ORIGIN}/api/auth/${name}/start?next=/link${session ? "&intent=link" : ""}`,
    { headers: session ? { cookie: session } : {} }), env);
  const to = new URL(start.headers.get("location")!);
  const back = await worker.fetch(new Request(`${ORIGIN}/api/auth/${name}/callback?code=c&state=${to.searchParams.get("state")}`,
    { headers: { cookie: [cookieOf(start, "__Host-agmux_oauth"), session].filter(Boolean).join("; ") } }), env);
  const cookie = cookieOf(back, "__Host-agmux_teams") ?? session!;
  const me = await (await worker.fetch(new Request(`${ORIGIN}/api/auth/me`, { headers: { cookie } }), env)).json() as any;
  return { to, back, sent, cookie, me: me.data };
}

const xanom = (email: string, extra = {}) => ({ sub: "xa_1", email, email_verified: true, name: "Xan Om", ...extra });
const github = (email: string) => ({ id: 7, login: "octo", name: "Octo", email });

async function identity(env: Env, user: string, name: string) {
  await env.DB.prepare("INSERT INTO identities (provider, provider_user_id, user_id, created_at, email) SELECT ?, ?, id, '2026', email FROM users WHERE id = ?").bind(name, `${name}-${user}`, user).run();
}

afterEach(() => vi.unstubAllGlobals());

describe("sign in with Xanom", () => {
  it("makes an account, with no team, and proves the code is its own (PKCE)", async () => {
    const env = makeEnv(keys);
    const { to, back, sent, me } = await signIn(env, "xanom", xanom("new@example.test"));
    expect(to.origin + to.pathname).toBe("https://accounts.xanom.co/oauth/authorize");
    expect(to.searchParams.get("redirect_uri")).toBe(`${ORIGIN}/api/auth/xanom/callback`);
    expect(to.searchParams.get("code_challenge")).toBe(await sha256Base64Url(sent[0]!.get("code_verifier")!));
    expect(back.headers.get("location")).toBe("/link");
    expect(me).toMatchObject({ user: { display_name: "Xan Om", email: "new@example.test" }, providers: ["xanom"] });
    // The same person again.
    expect((await signIn(env, "xanom", xanom("new@example.test"))).me.user.id).toBe(me.user.id);
  });

  it("joins the GitHub or Google account with the same email, and leaves its name alone", async () => {
    const env = makeEnv(keys);
    await seedUser(env, "neel");
    await identity(env, "neel", "github");
    const { me } = await signIn(env, "xanom", xanom("Neel@Example.test"));
    expect(me).toMatchObject({ user: { id: "neel", display_name: "neel", email: "neel@example.test" }, providers: ["github", "xanom"] });
    expect((await signIn(env, "xanom", xanom("neel@example.test", { name: "Else" }))).me.user.display_name).toBe("neel");
  });

  it("picks the account that is in a team when two have the email", async () => {
    const env = makeEnv(keys);
    for (const id of ["a", "b"]) {
      await seedUser(env, id);
      await identity(env, id, id === "a" ? "github" : "google");
    }
    await env.DB.prepare("UPDATE identities SET email = 'both@example.test'").run();
    await seedTeam(env, "core", "b");
    expect((await signIn(env, "xanom", xanom("both@example.test"))).me.user.id).toBe("b");
  });

  it("doesn't match on an email Xanom hasn't checked", async () => {
    const env = makeEnv(keys);
    await seedUser(env, "neel");
    await identity(env, "neel", "github");
    expect((await signIn(env, "xanom", xanom("neel@example.test", { email_verified: false }))).me.user.id).not.toBe("neel");
  });

  it("a later GitHub sign-in joins the Xanom account, but GitHub and Google stay apart", async () => {
    const env = makeEnv(keys);
    const first = await signIn(env, "xanom", xanom("one@example.test"));
    expect((await signIn(env, "github", github("one@example.test"))).me.user.id).toBe(first.me.user.id);
    await seedUser(env, "solo");
    await identity(env, "solo", "google");
    expect((await signIn(env, "github", { ...github("solo@example.test"), id: 8 })).me.user.id).not.toBe("solo");
  });

  it("links to the signed-in account when the emails differ, once", async () => {
    const env = makeEnv(keys);
    const mine = await signIn(env, "github", github("work@example.test"));
    const linked = await signIn(env, "xanom", xanom("home@example.test"), mine.cookie);
    expect(linked.me).toMatchObject({ user: { id: mine.me.user.id, email: "work@example.test", display_name: "Octo" }, providers: ["github", "xanom"] });
    const other = await signIn(env, "google", { sub: "g9", email: "x@example.test", email_verified: true });
    const refused = await signIn(env, "xanom", xanom("home@example.test"), other.cookie);
    expect(decodeURIComponent(refused.back.headers.get("location")!)).toContain("This Xanom account is already linked");
  });

  it("an address someone gave up at Xanom doesn't open their account to its next owner", async () => {
    const env = makeEnv(keys);
    const first = await signIn(env, "xanom", xanom("old@example.test"));
    expect((await signIn(env, "xanom", xanom("new@example.test"))).me.user.id).toBe(first.me.user.id);
    expect((await signIn(env, "github", github("old@example.test"))).me.user.id).not.toBe(first.me.user.id);
  });

  it("doesn't link once you've signed out", async () => {
    const env = makeEnv(keys);
    const { cookie, me } = await signIn(env, "github", github("gh@example.test"));
    provider(xanom("xan@example.test"));
    const start = await worker.fetch(new Request(`${ORIGIN}/api/auth/xanom/start?intent=link`, { headers: { cookie } }), env);
    const state = new URL(start.headers.get("location")!).searchParams.get("state");
    await worker.fetch(new Request(`${ORIGIN}/api/auth/logout`, { method: "POST", headers: { cookie, origin: ORIGIN } }), env);
    const back = await worker.fetch(new Request(`${ORIGIN}/api/auth/xanom/callback?code=c&state=${state}`,
      { headers: { cookie: `${cookieOf(start, "__Host-agmux_oauth")}; ${cookie}` } }), env);
    expect(back.headers.get("location")).toContain("link_error=");
    expect(cookieOf(back, "__Host-agmux_teams")).toBeUndefined();
    expect((await signIn(env, "xanom", xanom("xan@example.test"))).me.user.id).not.toBe(me.user.id);
  });
});
