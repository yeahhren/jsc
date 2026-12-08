const { AsyncLocalStorage } = require("node:async_hooks");
const als = new AsyncLocalStorage();
als.run({ id: 1 }, async () => {
  console.log("sync", als.getStore());
  await null;
  console.log("after await", als.getStore());
  setTimeout(() => console.log("timer", als.getStore()), 5);
  await new Promise((r) => setTimeout(r, 10));
  console.log("after timer", als.getStore());
  await new Promise((r) => require("node:fs").readFile(__filename, () => { console.log("fs cb", als.getStore()); r(); }));
  await require("node:fs/promises").readFile(__filename);
  console.log("after fsp", als.getStore());
});
als.run({ id: 2 }, () => Promise.resolve().then(() => console.log("then2", als.getStore())));
console.log("outside", als.getStore());
console.log(require("node:punycode").toASCII("mañana.com"), require("node:sys") === require("node:util"));
