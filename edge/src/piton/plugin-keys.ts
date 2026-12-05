import { b64urlEncode, parseEd25519PublicKey, verifyEd25519 } from "../cloud/crypto";
import { readJsonBody } from "../http";

const ID = /^[A-Za-z0-9_-]{1,128}$/;
const json = (value: unknown, status = 200) => Response.json(value, { status, headers: { "cache-control": "no-store" } });
const parseKey = (value: unknown): string | undefined => {
  if (typeof value !== "string") return;
  const bytes = parseEd25519PublicKey(value);
  return bytes && b64urlEncode(bytes) === value ? value : undefined;
};
interface KeyRow { key: string; deviceId: string; createdAt: number; revokedAt: number | null; fingerprint: string }

/** Space-scoped public keys only. No Provider credentials or account directory. */
export class PluginKeys {
  constructor(private readonly sql: SqlStorage) {
    sql.exec("CREATE TABLE IF NOT EXISTS plugin_keys (key TEXT PRIMARY KEY, device TEXT NOT NULL, created_at INTEGER NOT NULL, revoked_at INTEGER, fingerprint TEXT NOT NULL)");
  }
  private get(key: string): KeyRow | undefined {
    const row = [...this.sql.exec("SELECT key, device AS deviceId, created_at AS createdAt, revoked_at AS revokedAt, fingerprint FROM plugin_keys WHERE key = ?", key)][0];
    return row as unknown as KeyRow | undefined;
  }
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const parts = url.pathname.split("/").filter(Boolean);
    if (parts.length === 1 && request.method === "GET") {
      const since = Number(url.searchParams.get("since") ?? 0);
      if (!Number.isSafeInteger(since) || since < 0) return json({ error: "invalid_since" }, 400);
      const now = Date.now();
      const keys = [...this.sql.exec("SELECT key, device AS deviceId, created_at AS createdAt, revoked_at AS revokedAt, fingerprint FROM plugin_keys WHERE created_at > ? OR revoked_at > ? ORDER BY created_at, key", since, since)];
      return json({ keys, now });
    }
    if (parts.length === 1 && request.method === "POST") {
      const body = await readJsonBody(request, 1024) as { key?: unknown; deviceId?: unknown; proof?: unknown } | undefined;
      const key = parseKey(body?.key);
      if (!key) return json({ error: "invalid_key" }, 400);
      if (typeof body?.deviceId !== "string" || !ID.test(body.deviceId)) return json({ error: "invalid_device" }, 400);
      if (typeof body.proof !== "string" || !await verifyEd25519(key, `piton-plugin-key:v1:${key}`, body.proof)) return json({ error: "invalid_proof" }, 400);
      const raw = parseEd25519PublicKey(key)!;
      const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", raw)).subarray(0, 16);
      const fingerprint = [...digest].map(b => b.toString(16).padStart(2, "0")).join("").match(/.{4}/g)!.join(" ");
      // All awaits precede the read/check/write so concurrent re-registration cannot rebind a key.
      const previous = this.get(key);
      if (previous?.revokedAt !== null && previous !== undefined) return json({ error: "key_revoked" }, 409);
      if (previous && previous.deviceId !== body.deviceId) return json({ error: "key_taken" }, 409);
      if (!previous) {
        const now = Date.now();
        const recent = [...this.sql.exec("SELECT count(*) AS n FROM plugin_keys WHERE created_at > ?", now - 86_400_000)][0]!.n as number;
        if (recent >= 20) return json({ error: "rate_limited" }, 429);
        this.sql.exec("INSERT INTO plugin_keys VALUES (?, ?, ?, NULL, ?)", key, body.deviceId, now, fingerprint);
      }
      return json({ key, registered: true }, 201);
    }
    if (parts.length === 2) {
      const key = parseKey(parts[1]);
      const row = key ? this.get(key) : undefined;
      if (!row) return json({ error: "unknown_key" }, 404);
      if (request.method === "GET") return json({ ...row, username: null, mine: true, revoked: row.revokedAt !== null, verified: false, firstSeen: row.createdAt });
      if (request.method === "DELETE") {
        this.sql.exec("UPDATE plugin_keys SET revoked_at = coalesce(revoked_at, ?) WHERE key = ?", Date.now(), key!);
        return json({ revoked: true });
      }
    }
    return json({ error: "method_not_allowed" }, 405);
  }
}

export async function verifiedCaller(namespace: DurableObjectNamespace, url: URL, target: string, connId: string): Promise<string | undefined> {
  const device = url.searchParams.get("callerDevice");
  const key = parseKey(url.searchParams.get("callerKey"));
  const timestamp = url.searchParams.get("callerTs");
  const proof = url.searchParams.get("callerProof");
  if (!device || !ID.test(device) || !key || !timestamp || !/^\d{1,16}$/.test(timestamp) || !proof) return;
  const ts = Number(timestamp);
  if (!Number.isSafeInteger(ts) || Math.abs(Date.now() - ts) > 5 * 60_000) return;
  // Compatibility proof prefix retained with the original RPC wire protocol.
  if (!await verifyEd25519(key, `zeron-device-link:v1:${target}:${connId}:${ts}`, proof)) return;
  const room = namespace.get(namespace.idFromName("piton-blobs-v1"));
  const response = await room.fetch(`https://blobs/plugin-keys/${key}`);
  if (!response.ok) return;
  const row = await response.json<KeyRow>();
  return row.revokedAt === null && row.deviceId === device ? device : undefined;
}
