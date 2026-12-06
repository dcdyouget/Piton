import type { Env } from "../env";
import { ChatRoom as UpstreamChatRoom } from "../chat-room";
import { RegistryRoom as UpstreamRegistryRoom } from "../registry-room";
import type { Row } from "../registry-core";
import { chatRoute } from "../chat-route";
import { deviceParam, forward } from "../forward";
import { handleAttachmentBlob, handleToolSidecarBlob } from "../attachment-blobs";
import { authenticateLink, validConfig, type LinkConfig } from "./auth";
import { previewRoute } from "../preview-route";
import { verifiedCaller } from "./plugin-keys";
import { adminPage } from "./admin";
export { PeerRoom } from "./peer-room";
import { sqliteBucket } from "./blob-room";
export { DeviceRoom } from "../device-room";
export { BlobRoom } from "./blob-room";

interface PitonEnv extends Env { PITON_CONFIG: LinkConfig; BLOB_ROOMS: DurableObjectNamespace }
const adapt = (env: PitonEnv): Env => ({ ...env, BLOBS: sqliteBucket(env.BLOB_ROOMS) });
export class RegistryRoom extends UpstreamRegistryRoom {
  constructor(ctx: DurableObjectState, env: PitonEnv) { super(ctx, adapt(env)); }
}
export class ChatRoom extends UpstreamChatRoom {
  constructor(ctx: DurableObjectState, env: PitonEnv) { super(ctx, adapt(env)); }
}
const ID = /^[A-Za-z0-9_-]{1,128}$/;
const PART = /^[A-Za-z0-9._:#~-]{1,200}$/;
const json = (value: unknown, status = 200) => Response.json(value, { status, headers: { "cache-control": "no-store" } });
const attempts = new Map<string, { until: number; count: number }>();
function limited(request: Request): boolean {
  // Reverse proxy overwrites this header. Direct workerd listens on loopback only.
  const key = request.headers.get("x-real-ip") ?? "direct";
  const now = Date.now();
  if (attempts.size > 4096) for (const [k, v] of attempts) if (v.until < now) attempts.delete(k);
  let entry = attempts.get(key);
  if (!entry || entry.until < now) {
    if (attempts.size >= 8192) return true;
    entry = { until: now + 60_000, count: 0 }; attempts.set(key, entry);
  }
  return ++entry.count > 120;
}

export default {
  async fetch(request: Request, rawEnv: PitonEnv): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/admin" && request.method === "GET") return adminPage();
    if (url.pathname === "/health" && request.method === "GET") {
      const ok = validConfig(rawEnv.PITON_CONFIG);
      return json({ ok, service: "piton", protocolVersion: 1 }, ok ? 200 : 503);
    }
    if (!validConfig(rawEnv.PITON_CONFIG)) return json({ error: "server_not_configured" }, 503);
    if (url.searchParams.has("token") || url.searchParams.has("key")) return json({ error: "credentials_require_header" }, 400);
    const config = rawEnv.PITON_CONFIG;
    const management = url.pathname.startsWith("/admin/");
    const auth = await authenticateLink(request, management ? { ...config, keyHashes: config.adminKeyHashes } : config);
    if (!auth) { const blocked = limited(request); return json({ error: blocked ? "rate_limited" : "unauthenticated" }, blocked ? 429 : 401); }
    if (url.pathname === "/link/identity" && request.method === "GET") {
      return json({ protocolVersion: config.protocolVersion, serverId: config.serverId, spaceId: config.spaceId, identity: config.identity });
    }
    // Credentials have served their only purpose; never forward them into rooms.
    const headers = new Headers(request.headers);
    headers.delete("authorization");
    request = new Request(request, { headers });
    const env = adapt(rawEnv);
    const parts = url.pathname.split("/").filter(Boolean);
    try {
      if (url.pathname === "/admin/cleanup" && request.method === "POST") {
        const bucket = rawEnv.BLOB_ROOMS.get(rawEnv.BLOB_ROOMS.idFromName("piton-blobs-v1"));
        return await bucket.fetch("https://blobs/cleanup", { method: "POST" });
      }
      if (url.pathname === "/admin/status" && request.method === "GET") {
        const response = await forward(env.REGISTRY_ROOMS, `reg1/${auth.orgId}/${auth.userId}`, request, auth, "/rows", "");
        const registry = await response.json<{ rows: Row[] }>();
        const devices = await Promise.all(registry.rows.filter(r => r.kind === "devices" && !r.deleted).slice(0, 256).map(async row => {
          const status = await forward(env.DEVICE_ROOMS, `d2/${row.id}`, request, auth, "/status", "");
          return { ...row, connection: status.ok ? await status.json() : { hostConnected: false } };
        }));
        return json({ service: "piton", protocolVersion: 1, serverId: config.serverId, spaceId: config.spaceId, devices });
      }
      if (parts[0] === "plugin-keys" && parts.length <= 2) {
        const bucket = rawEnv.BLOB_ROOMS.get(rawEnv.BLOB_ROOMS.idFromName("piton-blobs-v1"));
        return await bucket.fetch(request);
      }
      const peer = previewRoute(request, env, auth);
      if (peer) return await peer;
      const chat = chatRoute(request, env, auth.userId, auth.orgId);
      if (chat) return await chat;
      if (parts[0] === "registry" && parts.length === 3 && ID.test(parts[1]!)) {
        if (parts[1] !== auth.orgId) return json({ error: "forbidden" }, 403);
        const route = parts[2]!;
        const methods: Record<string, string[]> = { ws: ["GET"], stats: ["GET"], rows: ["GET"], push: ["POST"], reset: ["POST"] };
        if (methods[route]?.includes(request.method)) {
          if (route === "ws" && request.headers.get("upgrade")?.toLowerCase() !== "websocket") return json({ error: "expected_websocket" }, 426);
          return await forward(env.REGISTRY_ROOMS, `reg1/${auth.orgId}/${auth.userId}`, request, auth, `/${route}`, route === "ws" ? `?${deviceParam(url).slice(1)}` : url.search);
        }
      }
      if (parts[0] === "device" && ID.test(parts[1] ?? "")) {
        const device = parts[1]!;
        const route = parts[2];
        if (route === "ws" && parts.length === 3 && request.method === "GET") {
          if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") return json({ error: "expected_websocket" }, 426);
          const role = url.searchParams.get("role") === "host" ? "host" : "client";
          const connId = url.searchParams.get("connId") ?? crypto.randomUUID();
          if (!ID.test(connId)) return json({ error: "bad_connection_id" }, 400);
          const caller = role === "client" ? await verifiedCaller(rawEnv.BLOB_ROOMS, url, device, connId) : undefined;
          const nudgeAck = role === "host" && url.searchParams.get("nudgeAck") === "1" ? "&nudgeAck=1" : "";
          return await forward(env.DEVICE_ROOMS, `d2/${device}`, request, auth, "/ws", `?role=${role}&connId=${connId}${nudgeAck}`, undefined, caller);
        }
        if (parts.length === 3 && ((route === "status" && request.method === "GET") || (route === "nudge" && request.method === "POST")))
          return await forward(env.DEVICE_ROOMS, `d2/${device}`, request, auth, `/${route}`, "");
        if (parts.length === 4 && route === "sidecar" && /^[a-z0-9-]{1,64}$/.test(parts[3]!))
          return await forward(env.DEVICE_ROOMS, `d2/${device}`, request, auth, `/sidecar/${parts[3]}`, "");
      }
      if (parts[0] === "blob" && ID.test(parts[1] ?? "")) {
        if (parts.length === 4 && parts[2] === "attachments" && ID.test(parts[3]!))
          return await handleAttachmentBlob(request, env, auth, parts[1]!, parts[3]!);
        if (parts.length === 3) {
          let part: string;
          try { part = decodeURIComponent(parts[2]!); } catch { return json({ error: "bad_part_id" }, 400); }
          if (!PART.test(part)) return json({ error: "bad_part_id" }, 400);
          return await handleToolSidecarBlob(request, env, auth, parts[1]!, part, 1024 * 1024);
        }
      }
      return json({ error: "not_found" }, 404);
    } catch {
      console.error("piton: request failed");
      return json({ error: "internal_error" }, 500);
    }
  }
};
