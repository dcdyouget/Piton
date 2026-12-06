/** Complete the peer's close handshake on the pinned hibernation runtime. */
export function replyToWebSocketClose(ws: WebSocket, code: number, reason: string): void {
  // An abnormal disconnect has no Close frame to acknowledge.
  if (code === 1006 || ws.readyState === WebSocket.CLOSED) return;
  try {
    if (code >= 1000 && code < 5000 && ![1004, 1005, 1015].includes(code)) {
      ws.close(code, reason);
    } else {
      ws.close();
    }
  } catch {
    // A transport failure must not prevent the room's disconnect cleanup.
  }
}
