import { createBlobStore, type BlobStore } from "../blobs";
import { PluginKeys } from "./plugin-keys";
import { quotaOf } from "../attachment-blobs";
import type { Env } from "../env";
import { readCapped } from "../read-capped";

interface Metadata {
  key: string; size: number; etag: string; uploaded: string; sha256: string;
  httpMetadata?: R2HTTPMetadata; customMetadata?: Record<string, string>;
}
const MAX_BYTES = 32 * 1024 * 1024;
const hex = (bytes: ArrayBuffer | ArrayBufferView) => [...(ArrayBuffer.isView(bytes) ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength) : new Uint8Array(bytes))].map(b => b.toString(16).padStart(2, "0")).join("");

/** Private bucket service; reachable only via a DO binding, never an HTTP route. */
export class BlobRoom implements DurableObject {
  private readonly blobs: BlobStore;
  private readonly keys: PluginKeys;
  constructor(private readonly ctx: DurableObjectState, private readonly env: Env) {
    ctx.storage.sql.exec("CREATE TABLE IF NOT EXISTS objects (key TEXT PRIMARY KEY, metadata TEXT NOT NULL)");
    this.blobs = createBlobStore(ctx.storage.sql);
    this.keys = new PluginKeys(ctx.storage.sql);
  }
  private meta(key: string): Metadata | undefined {
    const row = [...this.ctx.storage.sql.exec("SELECT metadata FROM objects WHERE key = ?", key)][0];
    return row ? JSON.parse(row.metadata as string) : undefined;
  }
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/plugin-keys" || url.pathname.startsWith("/plugin-keys/")) return this.keys.fetch(request);
    const key = url.searchParams.get("key") ?? "";
    if (url.pathname === "/cleanup" && request.method === "POST") {
      // Only transient attachment transfers expire; never transcript/checkpoint/tool data.
      const cutoff = new Date(Date.now() - 30 * 24 * 60 * 60 * 1000).toISOString();
      const removed = this.ctx.storage.transactionSync(() => {
        const rows = [...this.ctx.storage.sql.exec("SELECT key FROM objects WHERE key LIKE 'attachments/%' AND json_extract(metadata, '$.uploaded') < ? LIMIT 1000", cutoff)];
        for (const row of rows) { this.blobs.delete(row.key as string); this.ctx.storage.sql.exec("DELETE FROM objects WHERE key = ?", row.key); }
        return rows.length;
      });
      return Response.json({ removed, retentionDays: 30, morePossible: removed === 1000 });
    }
    if (url.pathname === "/list") {
      const prefix = url.searchParams.get("prefix") ?? "";
      const cursor = url.searchParams.get("cursor") ?? "";
      const limit = Math.max(1, Math.min(1000, Number(url.searchParams.get("limit")) || 1000));
      const rows = [...this.ctx.storage.sql.exec(
        "SELECT key, metadata FROM objects WHERE key > ? AND substr(key, 1, ?) = ? ORDER BY key LIMIT ?", cursor, prefix.length, prefix, limit + 1
      )];
      const truncated = rows.length > limit;
      const objects = rows.slice(0, limit).map(r => JSON.parse(r.metadata as string));
      return Response.json({ objects, truncated, ...(truncated ? { cursor: objects.at(-1)?.key } : {}) });
    }
    if (!key || key.length > 2048) return new Response(null, { status: 400 });
    if (request.method === "PUT") {
      const bytes = await readCapped(request, MAX_BYTES);
      if (!bytes) return new Response(null, { status: 413 });
      const sha256 = hex(await crypto.subtle.digest("SHA-256", bytes));
      const expected = request.headers.get("x-checksum");
      if (expected && expected !== sha256) return new Response(null, { status: 400 });
      const options = JSON.parse(request.headers.get("x-options") ?? "{}") as R2PutOptions;
      // Read the current etag after all awaits; the conditional update and chunks are one transaction.
      const stored = this.ctx.storage.transactionSync(() => {
        const current = this.meta(key);
        if (key.startsWith("attachments/")) {
          const prefix = key.split("/").slice(0, 2).join("/") + "/";
          const usage = [...this.ctx.storage.sql.exec("SELECT count(*) AS objects, coalesce(sum(json_extract(metadata, '$.size')), 0) AS bytes FROM objects WHERE key != ? AND substr(key, 1, ?) = ?", key, prefix.length, prefix)][0]!;
          const quota = quotaOf(this.env);
          if (Number(usage.objects) + 1 > quota.objects || Number(usage.bytes) + bytes.byteLength > quota.bytes) return "quota";
        }
        const condition = options.onlyIf as R2Conditional | undefined;
        if (condition?.etagMatches && condition.etagMatches !== current?.etag) return false;
        if (condition?.etagDoesNotMatch === "*" && current) return false;
        const metadata: Metadata = { key, size: bytes.byteLength, etag: crypto.randomUUID(), uploaded: new Date().toISOString(), sha256,
          httpMetadata: options.httpMetadata as R2HTTPMetadata, customMetadata: options.customMetadata };
        this.blobs.put(key, bytes);
        this.ctx.storage.sql.exec("INSERT OR REPLACE INTO objects VALUES (?, ?)", key, JSON.stringify(metadata));
        return metadata;
      });
      if (stored === "quota") return new Response(null, { status: 507 });
      return stored ? Response.json(stored) : new Response(null, { status: 412 });
    }
    if (request.method === "DELETE") {
      this.ctx.storage.transactionSync(() => {
        this.blobs.delete(key);
        this.ctx.storage.sql.exec("DELETE FROM objects WHERE key = ?", key);
      });
      return new Response(null, { status: 204 });
    }
    const meta = this.meta(key);
    if (!meta) return new Response(null, { status: 404 });
    return new Response(request.method === "HEAD" ? null : this.blobs.stream(key), {
      headers: { "x-metadata": JSON.stringify(meta), "content-length": String(meta.size) }
    });
  }
}

/** Only the R2 subset actually used by the retained routes/DO backups. */
export function sqliteBucket(namespace: DurableObjectNamespace): R2Bucket {
  const stub = namespace.get(namespace.idFromName("piton-blobs-v1"));
  const url = (key: string) => `https://blobs/object?key=${encodeURIComponent(key)}`;
  const object = (m: Metadata, response?: Response) => ({
    ...m, version: m.etag, httpEtag: `"${m.etag}"`, uploaded: new Date(m.uploaded), storageClass: "Standard",
    checksums: { sha256: Uint8Array.from(m.sha256.match(/../g)!, x => Number.parseInt(x, 16)).buffer },
    writeHttpMetadata(headers: Headers) { if (m.httpMetadata?.contentType) headers.set("content-type", m.httpMetadata.contentType); },
    ...(response ? { body: response.body, bodyUsed: false, arrayBuffer: () => response.arrayBuffer(), text: () => response.text(), json: () => response.json(), blob: () => response.blob() } : {})
  });
  return {
    async put(key: string, body: BodyInit | null, options: R2PutOptions = {}) {
      const headers = new Headers({ "x-options": JSON.stringify(options) });
      if (options.sha256) headers.set("x-checksum", typeof options.sha256 === "string" ? options.sha256 : hex(options.sha256));
      const response = await stub.fetch(url(key), { method: "PUT", headers, body });
      if (response.status === 412) return null;
      if (response.status === 507) { const error = new Error("attachment quota exceeded"); error.name = "QuotaExceededError"; throw error; }
      if (!response.ok) throw new Error(`blob write failed (${response.status})`);
      return object(await response.json<Metadata>());
    },
    async get(key: string) {
      const response = await stub.fetch(url(key));
      if (response.status === 404) return null;
      if (!response.ok) throw new Error("blob read failed");
      return object(JSON.parse(response.headers.get("x-metadata")!), response);
    },
    async head(key: string) {
      const response = await stub.fetch(url(key), { method: "HEAD" });
      if (response.status === 404) return null;
      if (!response.ok) throw new Error("blob head failed");
      return object(JSON.parse(response.headers.get("x-metadata")!));
    },
    async delete(keys: string | string[]) {
      for (const key of typeof keys === "string" ? [keys] : keys) {
        const response = await stub.fetch(url(key), { method: "DELETE" });
        if (!response.ok) throw new Error("blob delete failed");
      }
    },
    async list(options: R2ListOptions = {}) {
      const params = new URLSearchParams({ prefix: options.prefix ?? "", cursor: options.cursor ?? "", limit: String(options.limit ?? 1000) });
      const response = await stub.fetch(`https://blobs/list?${params}`);
      const page = await response.json<{ objects: Metadata[]; truncated: boolean; cursor?: string }>();
      return { ...page, objects: page.objects.map(m => object(m)), delimitedPrefixes: [] };
    }
  } as unknown as R2Bucket;
}
