const { parentPort, workerData, isMainThread, threadId } = require("node:worker_threads");
parentPort.postMessage({ boot: true, isMainThread, threadId, data: workerData });
parentPort.on("message", (m) => {
  if (m === "exit") process.exit(7);
  if (m === "throw") throw new TypeError("worker failure");
  parentPort.postMessage({ echo: m });
});
