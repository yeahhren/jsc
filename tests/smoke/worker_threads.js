const { Worker, MessageChannel, BroadcastChannel, isMainThread, parentPort, receiveMessageOnPort } = require("node:worker_threads");

const once = (emitter, name) => new Promise((resolve) => emitter.once(name, resolve));
const show = (v) => JSON.stringify(v, (k, x) => (typeof x === "bigint" ? `${x}n` : x));

(async () => {
  console.log("main", isMainThread, parentPort);

  const w = new Worker("./lib/worker_echo.js", { workerData: { n: 21, list: [1, 2, 3], when: new Date(0), nested: { map: new Map([["k", new Set([1])]]) }, big: 5n, u8: new Uint8Array([9, 8]) } });
  const boot = await once(w, "message");
  console.log("boot", boot.boot, boot.isMainThread, boot.threadId, boot.data.n, boot.data.list.join(","), boot.data.when.getTime(), boot.data.nested.map.get("k").has(1), boot.data.big, Array.from(boot.data.u8));
  w.postMessage({ deep: [1, { two: 2 }], text: "héllo", nothing: undefined, nan: NaN });
  const echo = await once(w, "message");
  console.log("echo", show(echo.echo.deep), echo.echo.text, "nothing" in echo.echo, Number.isNaN(echo.echo.nan));
  w.postMessage("exit");
  console.log("exit", await once(w, "exit"));

  const t = new Worker("./lib/worker_echo.js");
  await once(t, "message");
  t.postMessage("throw");
  const err = await once(t, "error");
  console.log("error", err instanceof Error, err.name, err.message);
  console.log("exit", await once(t, "exit"));

  const idle = new Worker("./lib/worker_idle.js");
  await once(idle, "online");
  console.log("terminated", await idle.terminate());

  const { port1, port2 } = new MessageChannel();
  port1.postMessage({ via: "channel", n: [1, 2] });
  console.log("receive", show(receiveMessageOnPort(port2).message), receiveMessageOnPort(port2));
  port2.on("message", (m) => {
    console.log("port2", show(m));
    port2.close();
  });
  port1.postMessage("second");
  await once(port2, "close");

  const a = new BroadcastChannel("room");
  const b = new BroadcastChannel("room");
  const heard = new Promise((resolve) => {
    b.onmessage = (event) => resolve(event.data);
  });
  a.postMessage({ hi: 1 });
  console.log("broadcast", show(await heard));
  a.close();
  b.close();
})();
