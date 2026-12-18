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
    this.peers = new Map();       // peerId -> { peerId, name, lastSeen, sharingScreen, micMuted }
    this.signals = new Map();     // peerId -> [Signal]
    this.messages = [];           // ChatMessage[]
    this.strokes = [];            // AnnotationStroke[]
    this.hostPeerId = null;       // First joiner is host; null = horizontal (equal rights) mode
    this.wasActive = false;
    this.closed = false;
  }

  pushSystem(body) {
    this.messages.push({
      id: crypto.randomUUID(),
      sender: "COM42",
      body,
      timestampISO: nowTime(),
      isSystem: true,
    });
    if (this.messages.length > 200) this.messages = this.messages.slice(-200);
  }

  canModerate(actorId) {
    if (!actorId || !this.peers.has(actorId)) return false;
    // Host has moderation rights; when hostPeerId === null (horizontal mode), everyone has equal rights
    return this.hostPeerId === null || this.hostPeerId === actorId;
  }

  pruneStale() {
    const now = Date.now();
    const before = this.peers.size;
    let hostTimedOut = false;
    for (const [id, p] of this.peers.entries()) {
      if (now - p.lastSeen > 12000) {
        if (id === this.hostPeerId) hostTimedOut = true;
        this.peers.delete(id);
        this.signals.delete(id);
      }
    }
    if (hostTimedOut) {
      this.hostPeerId = null;
      if (this.peers.size > 0) {
        this.pushSystem("Хозяин вышел — встреча перешла в горизонтальный режим (у всех равные права).");
      }
    }
    if (before > 0 && this.peers.size === 0 && this.wasActive) {
      this.wasActive = false;
      this.closed = true;
      this.hostPeerId = null;
      this.strokes = [];
      this.pushSystem("Конференция автоматически закрыта — все участники вышли.");
    }
  }

  async joinPeer(peerId, sender) {
    this.pruneStale();
    const wasEmpty = this.peers.size === 0;
    this.closed = false;
    this.wasActive = true;
    const name = (sender || "Гость").slice(0, 64);
    if (wasEmpty) {
      this.hostPeerId = peerId;
    }
    this.peers.set(peerId, {
      peerId,
      name,
      lastSeen: Date.now(),
      sharingScreen: false,
      micMuted: false,
    });
    this.pushSystem(
      this.hostPeerId === peerId
        ? `${name} создал встречу (хозяин)`
        : `${name} подключился к звонку`
    );
    return {
      peers: Array.from(this.peers.values()),
      hostPeerId: this.hostPeerId,
    };
  }

  async updatePeerStatus(peerId, status) {
    const p = this.peers.get(peerId);
    if (!p) return { ok: false };
    p.lastSeen = Date.now();
    if (typeof status.sharingScreen === "boolean") p.sharingScreen = status.sharingScreen;
    if (typeof status.micMuted === "boolean") p.micMuted = status.micMuted;
    return { ok: true };
  }

  async moderate(actorId, targetId, action) {
    this.pruneStale();
    if (!this.canModerate(actorId)) {
      return { ok: false, status: 403, error: "Только хозяин встречи может управлять участниками" };
    }
    const actor = this.peers.get(actorId);
    const target = this.peers.get(targetId);
    if (!actor || !target || actorId === targetId) {
      return { ok: false, status: 404, error: "Участник не найден" };
    }
    const q = this.signals.get(targetId) || [];
    if (action === "kick") {
      q.push({ from: actorId, to: targetId, type: "kicked", payload: JSON.stringify({ by: actor.name }) });
      this.signals.set(targetId, q);
      this.peers.delete(targetId);
      if (this.hostPeerId === targetId) this.hostPeerId = null;
      this.pushSystem(`${actor.name} отключил участника ${target.name}.`);
      return { ok: true };
    }
    if (action === "force_mute") {
      target.micMuted = true;
      q.push({ from: actorId, to: targetId, type: "force_mute", payload: JSON.stringify({ by: actor.name }) });
      this.signals.set(targetId, q);
      this.pushSystem(`${actor.name} выключил микрофон у ${target.name}.`);
      return { ok: true };
    }
    if (action === "stop_share") {
      target.sharingScreen = false;
      q.push({ from: actorId, to: targetId, type: "stop_share", payload: JSON.stringify({ by: actor.name }) });
      this.signals.set(targetId, q);
      this.pushSystem(`${actor.name} перехватил показ экрана у ${target.name}.`);
      return { ok: true };
    }
    return { ok: false, status: 400, error: "Неизвестное действие" };
  }

  async leavePeer(peerId, endForAll) {
    const leaver = this.peers.get(peerId)?.name || "Участник";
    const allowEndForAll = endForAll && (this.hostPeerId === null || this.hostPeerId === peerId);
    if (allowEndForAll) {
      for (const [id] of this.peers.entries()) {
        if (id !== peerId) {
          const q = this.signals.get(id) || [];
          q.push({ from: peerId, to: id, type: "room_closed", payload: "{}" });
          this.signals.set(id, q);
        }
      }
      this.peers.clear();
      this.hostPeerId = null;
      this.wasActive = false;
      this.closed = true;
      this.strokes = [];
      this.pushSystem(`${leaver} завершил конференцию для всех.`);
    } else {
      const wasHost = this.hostPeerId === peerId;
      this.peers.delete(peerId);
      this.signals.delete(peerId);
      if (wasHost) this.hostPeerId = null;
      if (this.peers.size === 0 && this.wasActive) {
        this.wasActive = false;
        this.closed = true;
        this.hostPeerId = null;
        this.strokes = [];
        this.pushSystem("Конференция автоматически закрыта — все участники вышли.");
      } else if (wasHost) {
        this.pushSystem(`${leaver} (хозяин) вышел — встреча перешла в горизонтальный режим (у всех равные права).`);
      } else {
        this.pushSystem(`${leaver} вышел из звонка`);
      }
    }
    return { ok: true, hostPeerId: this.hostPeerId };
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
      hostPeerId: this.hostPeerId,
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
      if (request.method === "POST" && action === "status") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.updatePeerStatus(body.peerId, body));
      }
      if (request.method === "POST" && action === "moderate") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.moderate(body.actorId, body.targetId, body.action);
        return jsonResponse(res, res.status || 200);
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

    return new Response("Not found", { status: 404 });
  },
};
