"use strict";
const EventEmitter = require("node:events");
const c = new EventEmitter();
Object.assign(c, { isPrimary: true, isMaster: true, isWorker: false, workers: {}, settings: {}, SCHED_NONE: 1, SCHED_RR: 2, schedulingPolicy: 2,
  fork() { throw new Error("cluster.fork is not supported by Overture"); }, setupPrimary() {}, setupMaster() {}, disconnect(cb) { if (cb) process.nextTick(cb); } });
module.exports = c;
