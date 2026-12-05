import { PreviewRoom } from "../preview-room";

/** Original peer transport shared by terminal streams and Provider OAuth callbacks.
 * The compatibility URL contains "preview", but website discovery is disabled.
 */
export class PeerRoom extends PreviewRoom {
  override async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    if (typeof message === "string" && message.length <= 1024 * 1024) {
      try {
        const value = JSON.parse(message);
        if (value?.type === "catalog" && (!Array.isArray(value.services) || value.services.length !== 0)) {
          ws.close(1008, "Website previews are disabled");
          return;
        }
      } catch { /* Upstream validates malformed frames and applies its rate budget. */ }
    }
    return super.webSocketMessage(ws, message);
  }
}
