"use strict";
const EventEmitter = require("events");
class MessagePort extends EventEmitter { postMessage() {} start() {} close() {} ref() {} unref() {} }
class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); } }
class Worker extends EventEmitter { constructor() { super(); throw new Error("worker_threads.Worker is not supported yet"); } }
module.exports = { isMainThread: true, parentPort: null, workerData: null, threadId: 0, resourceLimits: {}, Worker, MessageChannel, MessagePort, BroadcastChannel: class extends EventEmitter {}, SHARE_ENV: Symbol.for("nodejs.worker_threads.SHARE_ENV"), receiveMessageOnPort: () => undefined, markAsUntransferable() {}, getEnvironmentData() {}, setEnvironmentData() {} };
