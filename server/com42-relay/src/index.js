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
    this.peers = new Map();       // peerId -> { peerId, name, lastSeen, sharingScreen, micMuted, camOff }
    this.waiting = new Map();     // peerId -> { peerId, name, lastSeen, requestedAt }
    this.rejected = new Set();    // peerId rejected by host
    this.signals = new Map();     // peerId -> [Signal]
    this.messages = [];           // ChatMessage[]
    this.strokes = [];            // AnnotationStroke[]
    this.hostToken = null;        // Secret token of room creator (never in guest invite URL)
    this.hostName = null;
    this.hostPeerId = null;       // Active host peerId; null = horizontal mode (after host leaves)
    this.hostHasJoined = false;   // True once organizer has entered at least once
    this.waitingRoom = false;     // True when organizer requires admission approval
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
    // Host always has rights; if hostPeerId === null (horizontal mode), everyone in room has equal rights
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
    for (const [id, w] of this.waiting.entries()) {
      if (now - w.lastSeen > 15000) {
        this.waiting.delete(id);
      }
    }
    if (hostTimedOut) {
      this.hostPeerId = null;
      if (this.peers.size > 0) {
        this.pushSystem("Хозяин вышел — встреча перешла в горизонтальный режим (у всех равные права).");
      }
    }
    if (before > 0 && this.peers.size === 0 && this.waiting.size === 0 && this.wasActive) {
      this.wasActive = false;
      this.closed = true;
      this.hostPeerId = null;
      this.strokes = [];
      this.pushSystem("Конференция автоматически закрыта — все участники вышли.");
    }
  }

  async createRoom(hostToken, hostName, waitingRoom) {
    if (hostToken && (!this.hostToken || this.hostToken === hostToken)) {
      this.hostToken = String(hostToken).slice(0, 128);
      this.hostName = String(hostName || "Организатор").slice(0, 64);
      this.waitingRoom = waitingRoom !== false; // default true for organized meetings
      this.closed = false;
    }
    return { ok: true, waitingRoom: this.waitingRoom };
  }

  async joinPeer(peerId, sender, hostToken, micMuted, camOff) {
    this.pruneStale();
    const name = (sender || "Гость").slice(0, 64);
    const isCreator = Boolean(hostToken && this.hostToken && hostToken === this.hostToken);
    const claimNewHost = Boolean(hostToken && !this.hostToken && this.peers.size === 0);

    if (claimNewHost) {
      this.hostToken = String(hostToken).slice(0, 128);
      this.hostName = name;
      this.waitingRoom = true;
    }

    const isHost = isCreator || claimNewHost || (!this.hostToken && this.peers.size === 0);

    // If waiting room is enabled (or organizer hasn't arrived yet) and this is a guest -> Waiting Room!
    const hostNotYetArrived = Boolean(this.hostToken && !this.hostHasJoined && !isHost);
    const requiresApproval = !isHost && (hostNotYetArrived || this.waitingRoom);

    if (requiresApproval) {
      this.rejected.delete(peerId);
      this.waiting.set(peerId, {
        peerId,
        name,
        lastSeen: Date.now(),
        requestedAt: Date.now(),
        micMuted: !!micMuted,
        camOff: !!camOff,
      });
      return {
        status: "waiting",
        hostPresent: this.hostPeerId !== null,
        hostName: this.hostName,
        waitingRoom: this.waitingRoom,
      };
    }

    // Admitted directly (Host, or waiting room is disabled)
    this.closed = false;
    this.wasActive = true;
    this.waiting.delete(peerId);
    this.rejected.delete(peerId);

    if (isHost) {
      this.hostPeerId = peerId;
      this.hostHasJoined = true;
      this.hostName = name;
    }

    this.peers.set(peerId, {
      peerId,
      name,
      lastSeen: Date.now(),
      sharingScreen: false,
      micMuted: !!micMuted,
      camOff: !!camOff,
    });
    this.pushSystem(
      this.hostPeerId === peerId
        ? `${name} вошёл как хозяин встречи`
        : `${name} подключился к звонку`
    );
    return {
      status: "admitted",
      peers: Array.from(this.peers.values()),
      waiting: this.canModerate(peerId) ? Array.from(this.waiting.values()) : [],
      hostPeerId: this.hostPeerId,
      waitingRoom: this.waitingRoom,
    };
  }

  async admitGuest(actorId, targetId, allow, admitAll) {
    this.pruneStale();
    if (!this.canModerate(actorId)) {
      return { ok: false, status: 403, error: "Только хозяин может одобрять вход" };
    }
    const actor = this.peers.get(actorId);
    if (admitAll) {
      let count = 0;
      for (const [id, w] of Array.from(this.waiting.entries())) {
        this.waiting.delete(id);
        this.peers.set(id, {
          peerId: id,
          name: w.name,
          lastSeen: Date.now(),
          sharingScreen: false,
          micMuted: !!w.micMuted,
          camOff: !!w.camOff,
        });
        count++;
      }
      if (count > 0) this.pushSystem(`${actor.name} впустил всех ожидающих (${count}).`);
      return { ok: true, admitted: count };
    }
    const w = this.waiting.get(targetId);
    if (!w) return { ok: false, status: 404, error: "Гость уже не в комнате ожидания" };
    this.waiting.delete(targetId);
    if (allow) {
      this.peers.set(targetId, {
        peerId: targetId,
        name: w.name,
        lastSeen: Date.now(),
        sharingScreen: false,
        micMuted: !!w.micMuted,
        camOff: !!w.camOff,
      });
      this.pushSystem(`${actor.name} одобрил вход для ${w.name}.`);
    } else {
      this.rejected.add(targetId);
      this.pushSystem(`${actor.name} отклонил запрос на вход от ${w.name}.`);
    }
    return { ok: true };
  }

  async setWaitingRoom(actorId, enabled) {
    this.pruneStale();
    if (!this.canModerate(actorId)) {
      return { ok: false, status: 403, error: "Нет прав" };
    }
    this.waitingRoom = !!enabled;
    const actor = this.peers.get(actorId);
    this.pushSystem(
      this.waitingRoom
        ? `${actor.name} включил комнату ожидания (вход по одобрению).`
        : `${actor.name} отключил комнату ожидания (свободный вход).`
    );
    return { ok: true, waitingRoom: this.waitingRoom };
  }

  async updatePeerStatus(peerId, status) {
    const p = this.peers.get(peerId);
    if (!p) return { ok: false };
    p.lastSeen = Date.now();
    if (typeof status.sharingScreen === "boolean") p.sharingScreen = status.sharingScreen;
    if (typeof status.micMuted === "boolean") p.micMuted = status.micMuted;
    if (typeof status.camOff === "boolean") p.camOff = status.camOff;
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
    if (this.waiting.has(peerId)) {
      this.waiting.delete(peerId);
      return { ok: true, hostPeerId: this.hostPeerId };
    }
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
      for (const [id] of this.waiting.entries()) {
        this.rejected.add(id);
      }
      this.peers.clear();
      this.waiting.clear();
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
      if (this.peers.size === 0 && this.waiting.size === 0 && this.wasActive) {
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
    if (!this.peers.has(sig.from)) return { ok: false };
    const q = this.signals.get(sig.to) || [];
    q.push(sig);
    this.signals.set(sig.to, q);
    return { ok: true };
  }

  async addChat(peerId, sender, body) {
    if (peerId && !this.peers.has(peerId)) return { ok: false };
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
    } else if (peerId && this.waiting.has(peerId)) {
      this.waiting.get(peerId).lastSeen = Date.now();
    }
    this.pruneStale();

    // If this peer was rejected from waiting room -> return rejected status with zero room data!
    if (peerId && this.rejected.has(peerId)) {
      this.rejected.delete(peerId);
      return { status: "rejected", peers: [], signals: [], messages: [], strokes: [], closed: this.closed };
    }

    // If this peer is still waiting -> NEVER leak peers, signals, chat, or strokes!
    if (peerId && this.waiting.has(peerId)) {
      return {
        status: "waiting",
        hostPresent: this.hostPeerId !== null,
        hostName: this.hostName,
        waitingRoom: this.waitingRoom,
        peers: [],
        signals: [],
        messages: [],
        strokes: [],
        closed: this.closed,
      };
    }

    const sigs = peerId ? (this.signals.get(peerId) || []) : [];
    if (peerId) this.signals.delete(peerId);

    // If peer is neither in peers nor waiting (e.g. kicked), only return their pending signals (e.g. 'kicked')
    if (peerId && !this.peers.has(peerId)) {
      return {
        status: "removed",
        peers: [],
        waiting: [],
        hostPeerId: this.hostPeerId,
        waitingRoom: this.waitingRoom,
        signals: sigs,
        messages: [],
        strokes: [],
        closed: this.closed,
      };
    }

    return {
      status: "admitted",
      peers: Array.from(this.peers.values()),
      waiting: this.canModerate(peerId) ? Array.from(this.waiting.values()) : [],
      hostPeerId: this.hostPeerId,
      waitingRoom: this.waitingRoom,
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

      if (request.method === "POST" && action === "create") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.createRoom(body.hostToken, body.hostName, body.waitingRoom));
      }
      if (request.method === "POST" && action === "join") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.joinPeer(body.peerId, body.sender, body.hostToken, body.micMuted, body.camOff));
      }
      if (request.method === "POST" && action === "admit") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.admitGuest(body.actorId, body.targetId, body.allow !== false, !!body.admitAll);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "waiting-room") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.setWaitingRoom(body.actorId, body.enabled);
        return jsonResponse(res, res.status || 200);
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
        return jsonResponse(await stub.addChat(body.peerId, body.sender, body.body));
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
