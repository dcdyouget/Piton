import type { Verified } from "../auth";

export interface LinkConfig {
  protocolVersion: 1;
  serverId: string;
  spaceId: string;
  identity: { userId: string; orgId: string };
  keyHashes: string[];
  adminKeyHashes: string[];
}
const ID = /^[A-Za-z0-9_-]{1,128}$/;
const safeId = (value: unknown): value is string => typeof value === "string" && ID.test(value);
const HASH = /^[0-9a-f]{64}$/;
export function validConfig(value: unknown): value is LinkConfig {
  const c = value as LinkConfig | undefined;
  return !!c && c.protocolVersion === 1 && safeId(c.serverId) && safeId(c.spaceId) &&
    safeId(c.identity?.userId) && c.identity?.orgId === c.spaceId &&
    Array.isArray(c.keyHashes) && c.keyHashes.length > 0 && c.keyHashes.length <= 8 &&
    c.keyHashes.every(h => typeof h === "string" && HASH.test(h)) &&
    Array.isArray(c.adminKeyHashes) && c.adminKeyHashes.length > 0 && c.adminKeyHashes.length <= 8 &&
    c.adminKeyHashes.every(h => typeof h === "string" && HASH.test(h)) &&
    !c.adminKeyHashes.some(h => c.keyHashes.includes(h));
}
export async function authenticateLink(request: Request, config: LinkConfig): Promise<Verified | undefined> {
  // No development fallback, URL token, caller-supplied identity, or WorkOS JWT.
  const header = request.headers.get("authorization");
  if (!header || !/^Bearer [A-Za-z0-9_-]{32,256}$/i.test(header)) return;
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(header.slice(7))));
  let accepted = 0;
  for (const hash of config.keyHashes) {
    let difference = 0;
    for (let i = 0; i < digest.length; i++) difference |= digest[i]! ^ Number.parseInt(hash.slice(i * 2, i * 2 + 2), 16);
    accepted |= Number(difference === 0);
  }
  return accepted ? { ...config.identity, kind: "user" } : undefined;
}
