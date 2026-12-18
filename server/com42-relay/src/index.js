import { DurableObject } from "cloudflare:workers";
import guestHtml from "../../../web/com42-guest/index.html";

const CORS_HEADERS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type",
};

function jsonResponse(data, status = 200) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8", ...CORS_HEADERS },
  });
}

function nowTime() {
  const d = new Date();
  return `${String(d.getUTCHours()).padStart(2, "0")}:${String(d.getUTCMinutes()).padStart(2, "0")}`;
}

export class CallRoom extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.peers = new Map();       // peerId -> { peerId, name, lastSeen }
    this.signals = new Map();     // peerId -> [Signal]
    this.messages = [];           // ChatMessage[]
    this.strokes = [];            // AnnotationStroke[]
    this.wasActive = false;
    this.closed = false;
  }

  pruneStale() {
    const now = Date.now();
    const before = this.peers.size;
    for (const [id, p] of this.peers.entries()) {
      if (now - p.lastSeen > 12000) {
        this.peers.delete(id);
        this.signals.delete(id);
      }
    }
    if (before > 0 && this.peers.size === 0 && this.wasActive) {
      this.wasActive = false;
      this.closed = true;
      this.strokes = [];
      this.messages.push({
        id: crypto.randomUUID(),
        sender: "COM42",
        body: "Конференция автоматически закрыта — все участники вышли.",
        timestampISO: nowTime(),
        isSystem: true,
      });
    }
  }

  async joinPeer(peerId, sender) {
    this.pruneStale();
    this.closed = false;
    this.wasActive = true;
    const name = (sender || "Гость").slice(0, 64);
    this.peers.set(peerId, { peerId, name, lastSeen: Date.now() });
    this.messages.push({
      id: crypto.randomUUID(),
      sender: "COM42",
      body: `${name} подключился к звонку`,
      timestampISO: nowTime(),
      isSystem: true,
    });
    if (this.messages.length > 200) this.messages = this.messages.slice(-200);
    return { peers: Array.from(this.peers.values()) };
  }

  async leavePeer(peerId, endForAll) {
    const leaver = this.peers.get(peerId)?.name || "Участник";
    if (endForAll) {
      for (const [id] of this.peers.entries()) {
        if (id !== peerId) {
          const q = this.signals.get(id) || [];
          q.push({ from: peerId, to: id, type: "room_closed", payload: "{}" });
          this.signals.set(id, q);
        }
      }
      this.peers.clear();
      this.wasActive = false;
      this.closed = true;
      this.strokes = [];
      this.messages.push({
        id: crypto.randomUUID(),
        sender: "COM42",
        body: `${leaver} завершил конференцию для всех.`,
        timestampISO: nowTime(),
        isSystem: true,
      });
    } else {
      this.peers.delete(peerId);
      this.signals.delete(peerId);
      if (this.peers.size === 0 && this.wasActive) {
        this.wasActive = false;
        this.closed = true;
        this.strokes = [];
        this.messages.push({
          id: crypto.randomUUID(),
          sender: "COM42",
          body: "Конференция автоматически закрыта — все участники вышли.",
          timestampISO: nowTime(),
          isSystem: true,
        });
      } else {
        this.messages.push({
          id: crypto.randomUUID(),
          sender: "COM42",
          body: `${leaver} вышел из звонка`,
          timestampISO: nowTime(),
          isSystem: true,
        });
      }
    }
    return { ok: true };
  }

  async enqueueSignal(sig) {
    if (!sig || !sig.to || !sig.type) return { ok: false };
    const q = this.signals.get(sig.to) || [];
    q.push(sig);
    this.signals.set(sig.to, q);
    return { ok: true };
  }

  async addChat(sender, body) {
    const text = String(body || "").trim().slice(0, 2000);
    if (!text) return { ok: false };
    this.messages.push({
      id: crypto.randomUUID(),
      sender: String(sender || "Гость").slice(0, 64),
      body: text,
      timestampISO: nowTime(),
      isSystem: false,
    });
    if (this.messages.length > 200) this.messages = this.messages.slice(-200);
    return { ok: true };
  }

  async addAnnotation(req) {
    if (req.clear) {
      this.strokes = [];
    } else if (req.stroke) {
      this.strokes.push(req.stroke);
      if (this.strokes.length > 2000) this.strokes = this.strokes.slice(-1500);
    }
    return { ok: true };
  }

  async poll(peerId) {
    if (peerId && this.peers.has(peerId)) {
      this.peers.get(peerId).lastSeen = Date.now();
    }
    this.pruneStale();
    const sigs = peerId ? (this.signals.get(peerId) || []) : [];
    if (peerId) this.signals.delete(peerId);
    return {
      peers: Array.from(this.peers.values()),
      signals: sigs,
      messages: this.messages,
      strokes: this.strokes,
      closed: this.closed,
    };
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;

    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }

    if (request.method === "GET" && path === "/api/ice") {
      const fallback = {
        iceServers: [
          { urls: "stun:stun.cloudflare.com:3478" },
          { urls: "stun:stun.l.google.com:19302" },
          { urls: "stun:stun1.l.google.com:19302" },
        ],
        turnEnabled: false,
      };
      if (env.CF_TURN_KEY_ID && env.CF_TURN_API_TOKEN) {
        try {
          const r = await fetch(
            `https://rtc.live.cloudflare.com/v1/turn/keys/${env.CF_TURN_KEY_ID}/credentials/generate-ice-servers`,
            {
              method: "POST",
              headers: {
                Authorization: `Bearer ${env.CF_TURN_API_TOKEN}`,
                "Content-Type": "application/json",
              },
              body: JSON.stringify({ ttl: 86400 }),
            }
          );
          if (r.ok) {
            const data = await r.json();
            if (data.iceServers) {
              return jsonResponse({ iceServers: data.iceServers, turnEnabled: true });
            }
          }
        } catch (_) {}
      }
      return jsonResponse(fallback);
    }

    if (request.method === "GET" && (path === "/" || path.startsWith("/join/"))) {
      return new Response(guestHtml, {
        status: 200,
        headers: {
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "no-cache",
        },
      });
    }

    if (path.startsWith("/api/room/")) {
      const rest = path.slice("/api/room/".length).split("/");
      if (rest.length < 2) return jsonResponse({ error: "Not found" }, 404);
      const slug = decodeURIComponent(rest[0]).toLowerCase().replace(/[^a-z0-9_-]/g, "") || "general";
      const action = rest[1];
      const stub = env.CALL_ROOM.getByName(slug);

      if (request.method === "POST" && action === "join") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.joinPeer(body.peerId, body.sender));
      }
      if (request.method === "POST" && action === "leave") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.leavePeer(body.peerId, !!body.endForAll));
      }
      if (request.method === "POST" && action === "signal") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.enqueueSignal(body));
      }
      if (request.method === "POST" && action === "send") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.addChat(body.sender, body.body));
      }
      if (request.method === "POST" && action === "annotate") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.addAnnotation(body));
      }
      if (request.method === "GET" && (action === "poll" || action === "state")) {
        const peerId = url.searchParams.get("peerId") || "";
        return jsonResponse(await stub.poll(peerId));
      }
    }

    return new Response("Not Found", { status: 404 });
  },
};
