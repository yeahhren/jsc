"use strict";
const origin = Date.now();
const hr = __host.op("proc.hrtime");
const start = hr();
const marks = new Map();
const entries = [];
class PerformanceEntry {
  constructor(name, type, startTime, duration, detail) { this.name = name; this.entryType = type; this.startTime = startTime; this.duration = duration; this.detail = detail === undefined ? null : detail; }
  toJSON() { return { name: this.name, entryType: this.entryType, startTime: this.startTime, duration: this.duration, detail: this.detail }; }
}
const performance = {
  now: () => (hr() - start) / 1e6,
  timeOrigin: origin,
  mark(name, o) { const e = new PerformanceEntry(name, "mark", o && o.startTime !== undefined ? o.startTime : performance.now(), 0, o && o.detail); marks.set(name, e); entries.push(e); return e; },
  measure(name, a, b) {
    let s = 0, e = performance.now();
    if (typeof a === "object" && a) { if (a.start !== undefined) s = typeof a.start === "string" ? marks.get(a.start).startTime : a.start; if (a.end !== undefined) e = typeof a.end === "string" ? marks.get(a.end).startTime : a.end; }
    else { if (typeof a === "string") s = marks.get(a).startTime; if (typeof b === "string") e = marks.get(b).startTime; }
    const m = new PerformanceEntry(name, "measure", s, e - s);
    entries.push(m);
    return m;
  },
  getEntries: () => entries.slice(),
  getEntriesByName: (n, t) => entries.filter((e) => e.name === n && (!t || e.entryType === t)),
  getEntriesByType: (t) => entries.filter((e) => e.entryType === t),
  clearMarks(n) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === "mark" && (!n || entries[i].name === n)) entries.splice(i, 1); if (n) marks.delete(n); else marks.clear(); },
  clearMeasures(n) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === "measure" && (!n || entries[i].name === n)) entries.splice(i, 1); },
  toJSON: () => ({ timeOrigin: origin }),
  timerify: (fn) => fn,
  eventLoopUtilization: () => ({ idle: 0, active: 0, utilization: 0 }),
};
class PerformanceObserver { constructor(cb) { this.cb = cb; } observe() {} disconnect() {} takeRecords() { return []; } static get supportedEntryTypes() { return ["mark", "measure"]; } }
module.exports = { performance, PerformanceObserver, PerformanceEntry, monitorEventLoopDelay: () => ({ enable() {}, disable() {}, min: 0, max: 0, mean: 0, stddev: 0, percentile: () => 0, reset() {} }), constants: {} };
