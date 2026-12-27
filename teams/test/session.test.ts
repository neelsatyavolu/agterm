import { afterEach, describe, expect, it, vi } from "vitest";
import { authenticate, createDeviceToken } from "../src/session";
import { makeEnv, seedUser } from "./helpers/d1";

describe("authenticate", () => {
  afterEach(() => vi.useRealTimers());

  it("writes a device's last_seen_at at most once a minute", async () => {
    vi.useFakeTimers({ now: Date.parse("2026-12-26T12:00:00.000Z"), toFake: ["Date"] });
    const env = makeEnv();
    await seedUser(env, "emp1");
    const token = await createDeviceToken(env, "emp1", "dev1", null);
    const request = new Request("https://teams.test/api/me", { headers: { authorization: `Bearer ${token}` } });
    const seenAfter = async (seconds: number) => {
      vi.setSystemTime(Date.parse("2026-12-26T12:00:00.000Z") + seconds * 1000);
      expect(await authenticate(request, env)).toEqual({ userId: "emp1", deviceId: "dev1", via: "device" });
      return (await env.DB.prepare("SELECT last_seen_at FROM device_tokens").first<{ last_seen_at: string }>())?.last_seen_at;
    };
    expect(await seenAfter(0)).toBe("2026-12-26T12:00:00.000Z");
    expect(await seenAfter(59)).toBe("2026-12-26T12:00:00.000Z");
    expect(await seenAfter(60)).toBe("2026-12-26T12:01:00.000Z");
  });
});
