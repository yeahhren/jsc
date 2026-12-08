"use strict";
class Session { connect() {} connectToMainThread() {} disconnect() {} post(m, p, cb) { if (typeof p === "function") cb = p; if (cb) process.nextTick(cb, null, {}); } on() { return this; } }
module.exports = { Session, open() {}, close() {}, url: () => undefined, waitForDebugger() {}, console, Network: {} };
