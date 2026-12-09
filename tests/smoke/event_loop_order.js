const out = [];
const log = (s) => out.push(s);
setTimeout(() => log("timeout a"), 10);
setTimeout(() => log("timeout b"), 10);
setImmediate(() => log("immediate 1"));
setImmediate(() => {
  log("immediate 2");
  setImmediate(() => log("immediate nested"));
  process.nextTick(() => log("tick in immediate"));
  Promise.resolve().then(() => log("promise in immediate"));
});
const cleared = setImmediate(() => log("cleared immediate"));
clearImmediate(cleared);
const t = setTimeout(() => log("cleared timeout"), 10);
clearTimeout(t);
Promise.resolve().then(() => {
  log("promise 1");
  process.nextTick(() => log("tick from promise"));
}).then(() => log("promise 2"));
queueMicrotask(() => log("microtask"));
process.nextTick(() => {
  log("tick 1");
  Promise.resolve().then(() => log("promise from tick"));
  process.nextTick(() => log("tick nested"));
});
process.nextTick((a, b) => log("tick args " + a + b), 1, 2);
log("main");
let n = 0;
const iv = setInterval(() => {
  log("interval " + ++n);
  if (n === 3) clearInterval(iv);
}, 20);
setTimeout(() => {
  process.nextTick(() => log("tick after timer"));
  Promise.resolve().then(() => log("promise after timer"));
}, 80);
setTimeout(() => console.log(out.join("\n")), 200);
try {
  process.nextTick(5);
} catch (e) {
  log(e.code + " " + e.name);
}
