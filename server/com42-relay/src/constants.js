// Every retention period, lifetime and limit of the relay. Documented in README.md and API.md; change them together.

export const SECOND = 1000;
export const MINUTE = 60 * SECOND;
export const HOUR = 60 * MINUTE;
export const DAY = 24 * HOUR;

// --- Sign-in (login.dannie.cc, realm "projects") ---
export const DEFAULT_OIDC_ISSUER = "https://login.dannie.cc/realms/projects";
/** OIDC clients whose access tokens the relay accepts (`azp`). */
export const DEFAULT_OIDC_CLIENTS = ["off42"];
export const JWKS_CACHE_TTL = 10 * MINUTE;
/** A token with an unknown `kid` triggers at most one JWKS refetch per this interval. */
export const JWKS_REFETCH_MIN_INTERVAL = 30 * SECOND;
export const CLOCK_SKEW = 60 * SECOND;

// --- Room tokens (guests and signed-in people inside one room) ---
export const ROOM_TOKEN_TTL = 12 * HOUR;
export const ROOM_TOKEN_PREFIX = "rt1.";

// --- Retention ---
/** A message waiting for at least one intended recipient is deleted this long after it was sent. */
export const MESSAGE_TTL = 30 * DAY;
/** A file uploaded but never attached to a message is deleted after this. */
export const UNCLAIMED_FILE_TTL = 24 * HOUR;
/** A room with no activity (no request from any member) for this long is deleted completely. */
export const ROOM_IDLE_TTL = 30 * DAY;
/** Delivery receipts (sent/delivered/read per message id) are kept this long after their last change. */
export const RECEIPT_TTL = 30 * DAY;
/** Most messages kept per room; older ones are evicted (with their files) when new ones arrive. */
export const MAX_ROOM_MESSAGES = 300;
/** System notes ("X joined the call") live only in memory, at most this many, for this long. */
export const MAX_SYSTEM_NOTES = 50;
export const SYSTEM_NOTE_TTL = 2 * HOUR;
/** A directory entry (sub, Dannie ID, display name) not refreshed for this long is deleted. */
export const DIRECTORY_IDLE_TTL = 180 * DAY;
export const DIRECTORY_SWEEP_INTERVAL = DAY;

// --- Calls and presence ---
/** An unanswered call invitation (ring) disappears after this. */
export const CALL_RING_TTL = 45 * SECOND;
/** Answers to a call (accept/decline/cancel) wait this long for the other side to poll. */
export const CALL_EVENT_TTL = 45 * SECOND;
export const ONLINE_WINDOW = 45 * SECOND;
export const IN_CALL_TTL = 60 * SECOND;
export const PEER_STALE = 12 * SECOND;
export const WAITING_STALE = 15 * SECOND;
/** A silent peer stays listed as lost this long: its media may still flow although it cannot reach the relay. */
export const LOST_PEER_WINDOW = 60 * SECOND;
/** An unregistered room whose guest creator has been away this long gets the next person as its host. */
export const ABSENT_CREATOR_TTL = 2 * MINUTE;
/** The live call is stored on every change and at least this often; a record older than the window is not resumed. */
export const CALL_SAVE_INTERVAL = 30 * SECOND;
export const CALL_RESTORE_WINDOW = 90 * SECOND;
/** An admitted participant whose connection was lost may return without a new approval. */
export const REJOIN_WINDOW = 10 * MINUTE;

// --- Limits ---
export const MAX_MESSAGE_CHARS = 4000;
export const MAX_FILE_BYTES = 8 * 1024 * 1024;
/** All undelivered files of one room together. */
export const MAX_ROOM_FILE_BYTES = 512 * 1024 * 1024;
export const MAX_RECEIPTS = 1000;
export const FILE_CHUNK_CHARS = 90000;
export const MAX_NAME_CHARS = 64;
export const MAX_SLUG_CHARS = 80;
export const MAX_PRESENCE_IDS = 200;
export const MAX_SUMMARY_SLUGS = 60;
export const MAX_STROKES = 2000;

// --- Rate limits (per signed-in account, sliding window, memory of the directory object) ---
export const LOOKUP_LIMIT = { count: 20, window: 10 * MINUTE };
export const CALL_INVITE_LIMIT = { count: 30, window: 10 * MINUTE };
/** Room tokens issued per client IP address and room. */
/** TURN credentials per IP address over all rooms; beyond it a caller still gets STUN. An office shares one address. */
export const TURN_LIMIT = { count: 120, window: 10 * MINUTE };
export const ROOM_TOKEN_LIMIT = { count: 30, window: 10 * MINUTE };

export const ALLOWED_ORIGINS = ["https://com.off42.cc", "https://off42.cc", "https://www.off42.cc"];
