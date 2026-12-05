import { describe, expect, it } from "vitest";
import { authenticateLink, validConfig, type LinkConfig } from "./auth";
const key = "test_only_random_key_not_a_production_credential";
async function config(): Promise<LinkConfig> {
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(key)));
  return { protocolVersion: 1, serverId: "server-one", spaceId: "space-one", identity: { userId: "trusted-peers", orgId: "space-one" },
    adminKeyHashes: ["f".repeat(64)], keyHashes: [[...bytes].map(b => b.toString(16).padStart(2, "0")).join("")] };
}
describe("Piton link admission", () => {
  it("authenticates only configured hashes and ignores forged identity headers", async () => {
    const c = await config();
    const request = new Request("https://piton.test/link/identity", { headers: { authorization: `Bearer ${key}`, "x-zeron-auth-user": "attacker" } });
    expect(await authenticateLink(request, c)).toEqual({ userId: "trusted-peers", orgId: "space-one", kind: "user" });
    expect(await authenticateLink(new Request("https://piton.test", { headers: { authorization: "Bearer user@org" } }), c)).toBeUndefined();
    expect(await authenticateLink(new Request(`https://piton.test?token=${key}`), c)).toBeUndefined();
    expect(await authenticateLink(request, { ...c, keyHashes: ["0".repeat(64)] })).toBeUndefined();
  });
  it("fails closed for malformed identity and empty/revoked key configuration", async () => {
    const c = await config();
    expect(validConfig(c)).toBe(true);
    for (const bad of [undefined, {}, { ...c, serverId: 123 }, { ...c, spaceId: "../space" }, { ...c, keyHashes: [] }, { ...c, identity: { userId: "peers", orgId: "other" } }, { ...c, keyHashes: [key] }]) expect(validConfig(bad)).toBe(false);
  });
});
