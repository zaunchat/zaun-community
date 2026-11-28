// Minimal client for the simplex-chat CLI WebSocket API (`simplex-chat -p PORT`).
// Requests: {"corrId": "...", "cmd": "..."}; responses: {"corrId": "...", "resp": {...}};
// events: {"resp": {...}} without corrId. Every frame is appended to <logDir>/<name>.jsonl.
import { appendFileSync } from "node:fs";

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export class Chat {
  constructor(name, port, logDir) {
    this.name = name;
    this.port = port;
    this.log = `${logDir}/${name}.jsonl`;
    this.events = [];
    this.pending = new Map();
    this.seq = 0;
    this.waiters = new Set();
  }

  async connect(timeoutMs = 60000) {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      try {
        await new Promise((resolve, reject) => {
          const ws = new WebSocket(`ws://127.0.0.1:${this.port}`);
          ws.onopen = () => { this.ws = ws; resolve(); };
          ws.onerror = (e) => reject(new Error(`ws error ${this.name}: ${e.message ?? e}`));
          ws.onmessage = (m) => this.#onMessage(m.data);
          ws.onclose = () => { if (this.ws === ws) this.ws = undefined; };
        });
        return;
      } catch (e) {
        if (Date.now() > deadline) throw e;
        await sleep(500);
      }
    }
  }

  #onMessage(data) {
    const text = typeof data === "string" ? data : Buffer.from(data).toString("utf8");
    appendFileSync(this.log, JSON.stringify({ t: new Date().toISOString(), in: JSON.parse(text) }) + "\n");
    const msg = JSON.parse(text);
    if (msg.corrId && this.pending.has(msg.corrId)) {
      const { resolve } = this.pending.get(msg.corrId);
      this.pending.delete(msg.corrId);
      resolve(msg.resp);
    } else {
      this.events.push(msg.resp);
      for (const w of this.waiters) w();
    }
  }

  // Send a command; resolves with the response object (never rejects on chat errors).
  cmd(cmd, timeoutMs = 60000) {
    const corrId = String(++this.seq);
    appendFileSync(this.log, JSON.stringify({ t: new Date().toISOString(), out: { corrId, cmd } }) + "\n");
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(corrId);
        reject(new Error(`${this.name}: timeout on ${cmd.slice(0, 120)}`));
      }, timeoutMs);
      this.pending.set(corrId, { resolve: (r) => { clearTimeout(timer); resolve(r); } });
      this.ws.send(JSON.stringify({ corrId, cmd }));
    });
  }

  mark() { return this.events.length; }

  // Wait for an event matching pred among events[since..]; resolves with the event, or
  // with undefined on timeout (timeouts are results, not crashes).
  waitFor(pred, { since = 0, timeoutMs = 30000 } = {}) {
    return new Promise((resolve) => {
      let i = since;
      const check = () => {
        for (; i < this.events.length; i++) {
          if (pred(this.events[i])) { cleanup(); resolve(this.events[i]); return true; }
        }
        return false;
      };
      const timer = setTimeout(() => { cleanup(); resolve(undefined); }, timeoutMs);
      const cleanup = () => { clearTimeout(timer); this.waiters.delete(check); };
      if (!check()) this.waiters.add(check);
    });
  }

  close() { try { this.ws?.close(); } catch {} }
}

export const isType = (t) => (e) => e?.type === t;

// Extract [chatInfo, chatItem] pairs from newChatItems events.
export function newItems(e) {
  if (e?.type !== "newChatItems") return [];
  return e.chatItems.map((ac) => [ac.chatInfo, ac.chatItem]);
}

export function msgContentOf(chatItem) {
  const c = chatItem?.content;
  return c?.msgContent;
}

export function b64url(bytes) {
  return Buffer.from(bytes).toString("base64").replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
