"use strict";
const { Readable } = require("stream");
const out = [];
const log = (s) => out.push(s);
function mk(name, opts) {
  const r = new Readable({ read() {}, ...opts });
  r.once("end", () => log(name + ":end ended=" + r.readableEnded));
  r.once("close", () => log(name + ":close"));
  return r;
}
const a = mk("unconsumedNull");
a.push(null);
const b = mk("unconsumedData");
b.push(Buffer.from("x"));
b.push(null);
const c = mk("resumeAfterNull");
c.push(Buffer.from("y"));
c.push(null);
const d = mk("readAfterNull");
d.push(null);
const e = mk("readDataAfterNull", { objectMode: true });
e.push(1);
e.push(2);
e.push(null);
const f = mk("lateResume");
f.push(Buffer.from("z"));
f.push(null);
const g = mk("readableListener");
g.push(Buffer.from("w"));
g.push(null);
const h = mk("reqLike");
setImmediate(() => { h.push(Buffer.from("body")); h.push(null); });
const i = mk("emptyRead");
i.push(null);
setImmediate(() => {
  log("tick1 a.ended=" + a.readableEnded + " a.len=" + a.readableLength + " b.len=" + b.readableLength + " b.flowing=" + b.readableFlowing);
  c.resume();
  log("d.read=" + d.read());
  log("e.read=" + e.read() + "," + e.read() + "," + e.read());
  g.on("readable", () => { let x; while ((x = g.read()) !== null) log("g.read=" + x); log("g.readable"); });
  i.read(0);
  setTimeout(() => {
    log("t1 a.ended=" + a.readableEnded + " b.ended=" + b.readableEnded + " h.len=" + h.readableLength + " h.ended=" + h.readableEnded);
    f.on("data", (x) => log("f.data=" + x));
    h.resume();
    setTimeout(() => {
      log("t2 f.ended=" + f.readableEnded + " h.ended=" + h.readableEnded + " a.ended=" + a.readableEnded + " i.ended=" + i.readableEnded);
      console.log(out.join("\n"));
    }, 20);
  }, 20);
});
