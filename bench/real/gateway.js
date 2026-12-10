import { EventEmitter } from "node:events";

let seed = 2024;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

class Collection extends Map {
  filter(fn) {
    const out = new this.constructor[Symbol.species]();
    for (const [k, v] of this) if (fn(v, k, this)) out.set(k, v);
    return out;
  }
  find(fn) {
    for (const [k, v] of this) if (fn(v, k, this)) return v;
    return undefined;
  }
  map(fn) {
    const out = [];
    for (const [k, v] of this) out.push(fn(v, k, this));
    return out;
  }
  sweep(fn) {
    let n = 0;
    for (const [k, v] of this) if (fn(v, k, this)) { this.delete(k); n++; }
    return n;
  }
  get first() {
    return this.values().next().value;
  }
}

class Base {
  constructor(client) {
    Object.defineProperty(this, "client", { value: client });
  }
  _patch(data) { return data; }
}

class User extends Base {
  constructor(client, data) {
    super(client);
    this.id = data.id;
    this._patch(data);
  }
  _patch(data) {
    if ("username" in data) this.username = data.username;
    if ("discriminator" in data) this.discriminator = data.discriminator;
    this.bot = data.bot ?? false;
    this.avatar = data.avatar ?? null;
  }
  get tag() { return `${this.username}#${this.discriminator}`; }
  get createdTimestamp() { return Number(BigInt(this.id) >> 22n) + 1420070400000; }
  toString() { return `<@${this.id}>`; }
}

class Member extends Base {
  constructor(client, data, guild) {
    super(client);
    this.guild = guild;
    this.user = client.users._add(data.user);
    this._patch(data);
  }
  _patch(data) {
    this.nick = data.nick ?? null;
    this._roles = data.roles ?? [];
    this.joinedTimestamp = data.joined_at ? Date.parse(data.joined_at) : null;
  }
  get id() { return this.user.id; }
  get displayName() { return this.nick ?? this.user.username; }
  get roles() { return this._roles.map((r) => this.guild.roles.get(r)).filter(Boolean); }
  get permissions() { let p = 0n; for (const r of this.roles) p |= r.permissions; return p; }
}

class Role extends Base {
  constructor(client, data, guild) {
    super(client);
    this.id = data.id;
    this.guild = guild;
    this.name = data.name;
    this.position = data.position;
    this.permissions = BigInt(data.permissions);
  }
}

class Channel extends Base {
  constructor(client, data, guild) {
    super(client);
    this.id = data.id;
    this.guild = guild ?? null;
    this.name = data.name;
    this.type = data.type;
    this.messages = new Collection();
    this.lastMessageId = null;
  }
  get isText() { return this.type === 0 || this.type === 5; }
}

class Message extends Base {
  constructor(client, data) {
    super(client);
    this.id = data.id;
    this.channelId = data.channel_id;
    this.guildId = data.guild_id ?? null;
    this.author = client.users._add(data.author);
    this.content = data.content;
    this.mentions = (data.mentions ?? []).map((u) => client.users._add(u));
    this.embeds = data.embeds ?? [];
    this.editedTimestamp = null;
  }
  get channel() { return this.client.channels.get(this.channelId); }
  get guild() { return this.client.guilds.get(this.guildId) ?? null; }
  get member() { return this.guild?.members.get(this.author.id) ?? null; }
}

class Guild extends Base {
  constructor(client, data) {
    super(client);
    this.id = data.id;
    this.members = new Collection();
    this.roles = new Collection();
    this.channels = new Collection();
    this._patch(data);
  }
  _patch(data) {
    this.name = data.name;
    this.ownerId = data.owner_id;
    for (const r of data.roles ?? []) this.roles.set(r.id, new Role(this.client, r, this));
    for (const c of data.channels ?? []) {
      const ch = new Channel(this.client, c, this);
      this.channels.set(ch.id, ch);
      this.client.channels.set(ch.id, ch);
    }
    for (const m of data.members ?? []) this.members.set(m.user.id, new Member(this.client, m, this));
  }
  get memberCount() { return this.members.size; }
  get owner() { return this.members.get(this.ownerId) ?? null; }
}

class UserManager extends Collection {
  constructor(client) { super(); this.client = client; }
  static get [Symbol.species]() { return Collection; }
  _add(data) {
    const existing = this.get(data.id);
    if (existing) { existing._patch(data); return existing; }
    const u = new User(this.client, data);
    this.set(u.id, u);
    return u;
  }
}

const Events = {
  GuildCreate: "guildCreate",
  MessageCreate: "messageCreate",
  MessageUpdate: "messageUpdate",
  MessageDelete: "messageDelete",
  GuildMemberAdd: "guildMemberAdd",
  GuildMemberUpdate: "guildMemberUpdate",
  TypingStart: "typingStart",
  PresenceUpdate: "presenceUpdate",
  Raw: "raw",
};

class Client extends EventEmitter {
  constructor(options = {}) {
    super();
    this.options = { messageCacheSize: 50, ...options };
    this.users = new UserManager(this);
    this.guilds = new Collection();
    this.channels = new Collection();
    this.seq = 0;
    this.handlers = {
      GUILD_CREATE: (d) => {
        const g = new Guild(this, d);
        this.guilds.set(g.id, g);
        this.emit(Events.GuildCreate, g);
      },
      MESSAGE_CREATE: (d) => {
        const m = new Message(this, d);
        const ch = m.channel;
        if (ch) {
          ch.messages.set(m.id, m);
          ch.lastMessageId = m.id;
          if (ch.messages.size > this.options.messageCacheSize) ch.messages.delete(ch.messages.keys().next().value);
        }
        this.emit(Events.MessageCreate, m);
      },
      MESSAGE_UPDATE: (d) => {
        const m = this.channels.get(d.channel_id)?.messages.get(d.id);
        if (!m) return;
        const old = Object.assign(Object.create(Message.prototype), m);
        m.content = d.content ?? m.content;
        m.editedTimestamp = Date.parse(d.edited_timestamp);
        this.emit(Events.MessageUpdate, old, m);
      },
      MESSAGE_DELETE: (d) => {
        const ch = this.channels.get(d.channel_id);
        const m = ch?.messages.get(d.id);
        if (m) { ch.messages.delete(d.id); this.emit(Events.MessageDelete, m); }
      },
      GUILD_MEMBER_ADD: (d) => {
        const g = this.guilds.get(d.guild_id);
        if (!g) return;
        const m = new Member(this, d, g);
        g.members.set(m.id, m);
        this.emit(Events.GuildMemberAdd, m);
      },
      GUILD_MEMBER_UPDATE: (d) => {
        const m = this.guilds.get(d.guild_id)?.members.get(d.user.id);
        if (m) { m._patch(d); this.emit(Events.GuildMemberUpdate, m); }
      },
      TYPING_START: (d) => this.emit(Events.TypingStart, { channel: this.channels.get(d.channel_id), user: this.users.get(d.user_id) }),
      PRESENCE_UPDATE: (d) => this.emit(Events.PresenceUpdate, d.user?.id, d.status),
    };
  }
  onPacket(raw) {
    const packet = JSON.parse(raw);
    if (packet.s) this.seq = packet.s;
    if (packet.op !== 0) return;
    this.emit(Events.Raw, packet);
    const h = this.handlers[packet.t];
    if (h) h(packet.d);
  }
}

function snowflake(i) { return String((BigInt(1700000000000 + i * 1000) - 1420070400000n) << 22n | BigInt(i & 4095)); }

const packets = [];
let s = 1;
const G = 8;
const guildIds = [];
const channelIds = [];
const userIds = [];
for (let u = 0; u < 400; u++) userIds.push(snowflake(100000 + u));
for (let g = 0; g < G; g++) {
  const gid = snowflake(g + 1);
  guildIds.push(gid);
  const roles = [];
  for (let r = 0; r < 10; r++) roles.push({ id: snowflake(1000 + g * 10 + r), name: "role" + r, position: r, permissions: String(1n << BigInt(r * 3)) });
  const channels = [];
  for (let c = 0; c < 12; c++) { const id = snowflake(5000 + g * 12 + c); channels.push({ id, name: "chan-" + c, type: c % 4 === 3 ? 2 : 0 }); channelIds.push(id); }
  const members = [];
  for (let m = 0; m < 60; m++) {
    const uid = userIds[(g * 37 + m * 13) % userIds.length];
    members.push({ user: { id: uid, username: "user" + uid.slice(-4), discriminator: String(1000 + (m % 9000)), bot: m % 17 === 0 }, nick: m % 3 === 0 ? "nick" + m : null, roles: roles.filter((_, i) => (m + i) % 4 === 0).map((r) => r.id), joined_at: "2023-05-01T12:00:00.000Z" });
  }
  packets.push(JSON.stringify({ op: 0, s: s++, t: "GUILD_CREATE", d: { id: gid, name: "Guild " + g, owner_id: members[0].user.id, roles, channels, members } }));
}
const live = [];
let msgId = 1000000;
for (let i = 0; i < 30000; i++) {
  const r = rnd();
  const gi = (rnd() * G) | 0;
  const ch = channelIds[gi * 12 + ((rnd() * 12) | 0)];
  const uid = userIds[(gi * 37 + ((rnd() * 60) | 0) * 13) % userIds.length];
  let t;
  let d;
  if (r < 0.6) {
    t = "MESSAGE_CREATE";
    const id = snowflake(msgId++);
    live.push([ch, id]);
    const content = (rnd() < 0.3 ? "!" : "") + ["ping", "help", "roll 20", "stats", "hello there", "<@" + userIds[3] + "> look"][(rnd() * 6) | 0];
    d = { id, channel_id: ch, guild_id: guildIds[gi], author: { id: uid, username: "user" + uid.slice(-4), discriminator: "0001" }, content, mentions: content.includes("<@") ? [{ id: userIds[3], username: "user" + userIds[3].slice(-4), discriminator: "0003" }] : [], embeds: [] };
  } else if (r < 0.7 && live.length) {
    t = "MESSAGE_UPDATE";
    const [c, id] = live[live.length - 1 - ((rnd() * Math.min(live.length, 40)) | 0)];
    d = { id, channel_id: c, content: "edited " + i, edited_timestamp: "2024-01-01T00:00:00.000Z" };
  } else if (r < 0.75 && live.length) {
    t = "MESSAGE_DELETE";
    const [c, id] = live[live.length - 1 - ((rnd() * Math.min(live.length, 40)) | 0)];
    d = { id, channel_id: c };
  } else if (r < 0.8) {
    t = "GUILD_MEMBER_UPDATE";
    d = { guild_id: guildIds[gi], user: { id: uid, username: "user" + uid.slice(-4), discriminator: "0001" }, nick: "n" + i, roles: [] };
  } else if (r < 0.9) {
    t = "TYPING_START";
    d = { channel_id: ch, user_id: uid, timestamp: 1700000000 + i };
  } else {
    t = "PRESENCE_UPDATE";
    d = { user: { id: uid }, status: ["online", "idle", "dnd"][i % 3], guild_id: guildIds[gi] };
  }
  packets.push(JSON.stringify({ op: i % 50 === 0 ? 11 : 0, s: s++, t, d }));
}

function runOnce() {
  const client = new Client({ messageCacheSize: 30 });
  const stats = { cmds: 0, mentions: 0, edits: 0, deletes: 0, typing: 0, presence: 0, perms: 0n, names: 0, raw: 0 };
  const commands = new Map([
    ["ping", (m) => m.channel?.name.length ?? 0],
    ["help", (m) => m.guild?.memberCount ?? 0],
    ["roll", (m, args) => (Number(args[0]) * 7) % 20],
    ["stats", (m) => m.guild?.roles.size ?? 0],
  ]);
  client.on(Events.Raw, () => stats.raw++);
  client.on(Events.MessageCreate, (m) => {
    if (m.author.bot) return;
    if (m.content.startsWith("!")) {
      const [name, ...args] = m.content.slice(1).split(/\s+/);
      const cmd = commands.get(name);
      if (cmd) stats.cmds += cmd(m, args);
    }
  });
  client.on(Events.MessageCreate, (m) => {
    if (m.mentions.length) stats.mentions += m.mentions.length;
    const mem = m.member;
    if (mem) { stats.perms ^= mem.permissions; stats.names += mem.displayName.length; }
  });
  client.on(Events.MessageUpdate, (o, n) => { if (o.content !== n.content) stats.edits++; });
  client.on(Events.MessageDelete, (m) => { stats.deletes += m.author.tag.length; });
  client.once(Events.GuildCreate, (g) => { stats.names += g.name.length; });
  client.on(Events.TypingStart, ({ channel, user }) => { if (channel?.isText && user) stats.typing++; });
  client.on(Events.PresenceUpdate, (id, st) => { if (st === "online") stats.presence++; });
  for (const p of packets) client.onPacket(p);
  let cached = 0;
  for (const ch of client.channels.values()) cached += ch.messages.size;
  const bots = client.users.filter((u) => u.bot).size;
  const oldest = client.users.map((u) => u.createdTimestamp).reduce((a, b) => Math.min(a, b));
  const swept = client.users.sweep((u) => u.username.endsWith("7"));
  return [stats.cmds, stats.mentions, stats.edits, stats.deletes, stats.typing, stats.presence, String(stats.perms), stats.names, stats.raw, cached, bots, oldest, swept, client.seq, client.guilds.first?.owner?.displayName].join(",");
}

const t = Date.now();
let out = "";
for (let rep = 0; rep < 4; rep++) out = runOnce();
console.log("gateway", out, Date.now() - t);
