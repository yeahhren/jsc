const DURATION_S = Number(process.env.CHURN_SECONDS || process.argv[2] || 90);
const PHASE_S = Number(process.env.CHURN_PHASE || 10);

let seed = 90210;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const PHASES = [
  { name: "small", str: 24, arr: 8, mapN: 4, blob: 0 },
  { name: "large", str: 600, arr: 200, mapN: 40, blob: 4096 },
  { name: "mixed", str: 120, arr: 40, mapN: 12, blob: 512 },
  { name: "tiny", str: 8, arr: 2, mapN: 1, blob: 0 },
  { name: "huge", str: 2400, arr: 800, mapN: 80, blob: 16384 },
];

class Session {
  constructor(id, tick, ttl, p) {
    this.id = id;
    this.created = tick;
    this.expires = tick + ttl;
    this.user = { name: "user" + id, email: `u${id}@example.com`, roles: ["member"], prefs: { theme: id & 1 ? "dark" : "light", lang: "en" } };
    this.history = [];
    this.attrs = new Map();
    this.token = "t".repeat(16) + id.toString(36) + "x".repeat(Math.max(0, (p.str * rnd()) | 0));
    this.pinned = false;
    this.blob = p.blob ? new Uint8Array(1 + ((p.blob * rnd()) | 0)) : null;
    for (let i = 0; i < p.mapN; i++) this.attrs.set("k" + i, { v: i * id, s: "v" + i });
  }
  touch(tick, p) {
    this.history.push({ at: tick, path: "/p/" + (tick % 97), q: "a".repeat(1 + ((p.str * rnd() * 0.1) | 0)) });
    if (this.history.length > 20) this.history.splice(0, this.history.length - 20);
  }
}

const sessions = new Map();
const pinned = [];
const lru = [];
let tick = 0;
let nextId = 1;
let checksum = 0;

function handleRequest(p) {
  tick++;
  const body = { id: tick, items: [], tags: new Set(), meta: new Map() };
  const n = 1 + ((p.arr * rnd()) | 0);
  for (let i = 0; i < n; i++) body.items.push({ i, price: rnd() * 100, sku: "sku-" + ((rnd() * 1000) | 0) });
  for (let i = 0; i < 3; i++) body.tags.add("tag" + ((rnd() * 20) | 0));
  for (let i = 0; i < p.mapN; i++) body.meta.set("m" + i, [i, i * 2, "x" + i]);
  const json = JSON.stringify({ id: body.id, items: body.items.slice(0, 16), tags: [...body.tags] });
  const parsed = JSON.parse(json);
  const text = parsed.items.map((x) => x.sku).join(",") + "s".repeat((p.str * rnd()) | 0);
  checksum = (checksum + text.length + parsed.items.length) | 0;

  const r = rnd();
  if (r < 0.3) {
    const ttl = rnd() < 0.05 && pinned.length < 2000 ? 1e12 : 200 + ((rnd() * 60000) | 0);
    const s = new Session(nextId++, tick, ttl, p);
    sessions.set(s.id, s);
    if (ttl === 1e12 && pinned.length < 2000) { s.pinned = true; pinned.push(s); }
    lru.push(s.id);
  } else if (r < 0.8 && lru.length) {
    const id = lru[(rnd() * lru.length) | 0];
    const s = sessions.get(id);
    if (s) s.touch(tick, p);
  }
  return body;
}

function expire() {
  let w = 0;
  for (let i = 0; i < lru.length; i++) {
    const id = lru[i];
    const s = sessions.get(id);
    if (!s) continue;
    if (s.expires <= tick && !s.pinned) {
      sessions.delete(id);
      continue;
    }
    lru[w++] = id;
  }
  lru.length = w;
  while (sessions.size > 30000) {
    const id = lru.shift();
    sessions.delete(id);
  }
}

function mem() {
  const m = process.memoryUsage();
  return { rss: m.rss / 1048576, heap: m.heapUsed / 1048576 };
}

const start = Date.now();
const samples = [];
let peakRss = 0;
let peakHeap = 0;
let lastSample = start;
function sample(now) {
  const m = mem();
  const sec = Math.round((now - start) / 1000);
  const phase = PHASES[Math.floor(sec / PHASE_S) % PHASES.length].name;
  samples.push({ sec, phase, rss: m.rss, heap: m.heap, live: sessions.size });
  peakRss = Math.max(peakRss, m.rss);
  peakHeap = Math.max(peakHeap, m.heap);
  console.log(`t=${sec} phase=${phase} rss_mb=${m.rss.toFixed(1)} heap_mb=${m.heap.toFixed(1)} sessions=${sessions.size} ticks=${tick}`);
}

function loop() {
  return new Promise((resolve) => {
    const step = () => {
      const now = Date.now();
      const elapsed = (now - start) / 1000;
      if (elapsed >= DURATION_S) return resolve();
      const p = PHASES[Math.floor(elapsed / PHASE_S) % PHASES.length];
      for (let i = 0; i < 400; i++) handleRequest(p);
      if (tick % 4000 === 0) expire();
      if (now - lastSample >= 1000) {
        lastSample += 1000;
        sample(now);
      }
      setImmediate(step);
    };
    step();
  });
}

await loop();
const end = Date.now();
sample(end);
const byPhase = {};
const cycleLen = PHASE_S * PHASES.length;
for (const s of samples) {
  const cycle = Math.floor(s.sec / cycleLen);
  const k = s.phase + "@" + cycle;
  byPhase[k] = Math.max(byPhase[k] ?? 0, s.rss);
}
const firstCycle = samples.filter((s) => s.sec > 0 && s.sec < cycleLen).map((s) => s.rss);
const lastCycle = samples.filter((s) => s.sec >= DURATION_S - cycleLen).map((s) => s.rss);
const plateau1 = firstCycle.length ? Math.max(...firstCycle) : 0;
const plateauN = lastCycle.length ? Math.max(...lastCycle) : 0;
console.log("phase_peaks " + Object.entries(byPhase).map(([k, v]) => `${k}=${v.toFixed(1)}`).join(" "));
console.log(`summary final_rss_mb=${samples[samples.length - 1].rss.toFixed(1)} peak_rss_mb=${peakRss.toFixed(1)} peak_heap_mb=${peakHeap.toFixed(1)} first_cycle_peak=${plateau1.toFixed(1)} last_cycle_peak=${plateauN.toFixed(1)} growth=${(plateauN / (plateau1 || 1)).toFixed(2)} ticks=${tick} sessions=${sessions.size} pinned=${pinned.length}`);
console.log("churn", checksum !== 0 ? 1 : 0, end - start);
