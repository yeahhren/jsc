function arrowFactory(k) { return (x) => x * 2 + k; }
function freshEach(n) {
  let s = 0;
  let bad = 0;
  for (let i = 0; i < n; i++) {
    const f = arrowFactory(i & 15);
    const r = f(i);
    if (r !== i * 2 + (i & 15)) bad++;
    s += r;
  }
  return s + ":" + bad;
}

function mk(k) { return (x) => x * 2 + k; }
function setLoop(n) {
  const fs = new Set([mk(1), mk(2), mk(3)]);
  let s = 0;
  for (let i = 0; i < n; i++) {
    for (const f of fs) s += f(i);
  }
  return s;
}
function arrLoop(n) {
  const fs = [mk(10), mk(20)];
  let s = 0;
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < fs.length; j++) s += fs[j](i);
  }
  return s;
}

class Store {
  constructor() { this.listeners = new Set(); this.state = 0; }
  dispatch(a) {
    const s = (this.state = this.state + a);
    for (const l of this.listeners) l(s);
    return s;
  }
  subscribe(fn) { this.listeners.add(fn); return () => this.listeners.delete(fn); }
}
function counter(box, k) { return (s) => { box[k] += (s & 1) + k * 3; }; }
function storeRun(late) {
  const st = new Store();
  const box = [0, 0, 0];
  const un = st.subscribe(counter(box, 0));
  if (!late) st.subscribe(counter(box, 1));
  for (let i = 0; i < 4000; i++) {
    if (late && i === 2000) st.subscribe((s) => { box[2] += 1; });
    st.dispatch(i & 3);
    if (i === 3000) un();
  }
  return box.join(":");
}

console.log(freshEach(2000000));
console.log(setLoop(300000), arrLoop(300000));
const runs = [];
for (let r = 0; r < 4; r++) runs.push(storeRun(false), storeRun(true));
console.log(runs.join(" "));
