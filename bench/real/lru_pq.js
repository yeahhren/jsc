let seed = 5;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

class LRUNode {
  constructor(key, value, size) {
    this.key = key;
    this.value = value;
    this.size = size;
    this.prev = null;
    this.next = null;
  }
}

class LRUCache {
  #map = new Map();
  #head = null;
  #tail = null;
  #size = 0;
  hits = 0;
  misses = 0;
  evictions = 0;
  constructor({ maxSize, onEvict } = {}) {
    this.maxSize = maxSize;
    this.onEvict = onEvict;
  }
  get size() { return this.#map.size; }
  get bytes() { return this.#size; }
  #unlink(n) {
    if (n.prev) n.prev.next = n.next; else this.#head = n.next;
    if (n.next) n.next.prev = n.prev; else this.#tail = n.prev;
    n.prev = n.next = null;
  }
  #pushFront(n) {
    n.next = this.#head;
    if (this.#head) this.#head.prev = n;
    this.#head = n;
    if (!this.#tail) this.#tail = n;
  }
  get(key) {
    const n = this.#map.get(key);
    if (n === undefined) { this.misses++; return undefined; }
    this.hits++;
    if (n !== this.#head) { this.#unlink(n); this.#pushFront(n); }
    return n.value;
  }
  has(key) { return this.#map.has(key); }
  set(key, value, size = 1) {
    let n = this.#map.get(key);
    if (n) {
      this.#size += size - n.size;
      n.value = value;
      n.size = size;
      if (n !== this.#head) { this.#unlink(n); this.#pushFront(n); }
    } else {
      n = new LRUNode(key, value, size);
      this.#map.set(key, n);
      this.#pushFront(n);
      this.#size += size;
    }
    while (this.#size > this.maxSize && this.#tail) {
      const victim = this.#tail;
      this.#unlink(victim);
      this.#map.delete(victim.key);
      this.#size -= victim.size;
      this.evictions++;
      this.onEvict?.(victim.key, victim.value);
    }
    return this;
  }
  delete(key) {
    const n = this.#map.get(key);
    if (!n) return false;
    this.#unlink(n);
    this.#map.delete(key);
    this.#size -= n.size;
    return true;
  }
  *keys() { for (let n = this.#head; n; n = n.next) yield n.key; }
}

class PriorityQueue {
  constructor(compare = (a, b) => a - b) {
    this.heap = [];
    this.compare = compare;
  }
  get length() { return this.heap.length; }
  peek() { return this.heap[0]; }
  push(v) {
    const h = this.heap;
    h.push(v);
    let i = h.length - 1;
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (this.compare(h[i], h[p]) >= 0) break;
      [h[i], h[p]] = [h[p], h[i]];
      i = p;
    }
  }
  pop() {
    const h = this.heap;
    if (h.length === 0) return undefined;
    const top = h[0];
    const last = h.pop();
    if (h.length) {
      h[0] = last;
      let i = 0;
      const n = h.length;
      for (;;) {
        const l = 2 * i + 1;
        const r = l + 1;
        let m = i;
        if (l < n && this.compare(h[l], h[m]) < 0) m = l;
        if (r < n && this.compare(h[r], h[m]) < 0) m = r;
        if (m === i) break;
        const tmp = h[i]; h[i] = h[m]; h[m] = tmp;
        i = m;
      }
    }
    return top;
  }
}

class Job {
  constructor(id, priority, deadline, cost) {
    this.id = id;
    this.priority = priority;
    this.deadline = deadline;
    this.cost = cost;
  }
  get urgent() { return this.priority > 7; }
}

class Scheduler {
  constructor(workers) {
    this.ready = new PriorityQueue((a, b) => b.priority - a.priority || a.deadline - b.deadline || a.id - b.id);
    this.running = new PriorityQueue((a, b) => a.until - b.until || a.job.id - b.job.id);
    this.workers = workers;
    this.now = 0;
    this.done = 0;
    this.late = 0;
    this.urgent = 0;
  }
  submit(job) { this.ready.push(job); }
  step() {
    while (this.running.length < this.workers && this.ready.length) {
      const job = this.ready.pop();
      this.running.push({ job, until: this.now + job.cost });
    }
    const next = this.running.pop();
    if (!next) return false;
    this.now = next.until;
    this.done++;
    if (next.until > next.job.deadline) this.late++;
    if (next.job.urgent) this.urgent++;
    return true;
  }
}

function dijkstra(adj, src) {
  const dist = new Float64Array(adj.length).fill(Infinity);
  dist[src] = 0;
  const pq = new PriorityQueue((a, b) => a[0] - b[0]);
  pq.push([0, src]);
  while (pq.length) {
    const [d, u] = pq.pop();
    if (d > dist[u]) continue;
    for (const { to, w } of adj[u]) {
      const nd = d + w;
      if (nd < dist[to]) { dist[to] = nd; pq.push([nd, to]); }
    }
  }
  let s = 0;
  for (let i = 0; i < dist.length; i++) if (dist[i] !== Infinity) s += dist[i];
  return s;
}

const t = Date.now();
let evicted = 0;
const cache = new LRUCache({ maxSize: 5000, onEvict: (k, v) => { evicted += v.length & 1; } });
let checksum = 0;
for (let i = 0; i < 600000; i++) {
  const r = rnd();
  const key = r < 0.8 ? "k" + ((rnd() * 3000) | 0) : "k" + ((rnd() * 60000) | 0);
  const v = cache.get(key);
  if (v === undefined) cache.set(key, key + ":" + i, 1 + (i % 3));
  else checksum = (checksum + v.length) | 0;
  if (i % 97 === 0) cache.delete("k" + ((rnd() * 3000) | 0));
}
let firstKeys = 0;
for (const k of cache.keys()) { firstKeys += k.length; if (firstKeys > 1000) break; }

const sched = new Scheduler(8);
for (let i = 0; i < 120000; i++) {
  sched.submit(new Job(i, (rnd() * 10) | 0, i * 3 + ((rnd() * 200) | 0), 1 + ((rnd() * 40) | 0)));
  if (i % 4 === 0) sched.step();
}
while (sched.step());

const N = 6000;
const adj = [];
for (let i = 0; i < N; i++) {
  const edges = [];
  for (let k = 0; k < 6; k++) edges.push({ to: (i * 31 + k * 977 + ((rnd() * 100) | 0)) % N, w: 1 + ((rnd() * 50) | 0) });
  adj.push(edges);
}
let dsum = 0;
for (let s = 0; s < 8; s++) dsum += dijkstra(adj, s * 13);

console.log("lru_pq", checksum, cache.hits, cache.misses, cache.evictions, evicted, cache.size, cache.bytes, firstKeys, sched.done, sched.late, sched.urgent, sched.now, dsum, Date.now() - t);
